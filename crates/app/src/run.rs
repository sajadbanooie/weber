//! The platform shell (feature `run`): [`run`] owns the winit/wgpu
//! event loop, mapping OS input to the web event surface, waking on
//! timer deadlines, and repainting on demand. Apps that boot from the
//! generated module need no shell code of their own.

use std::sync::Arc;

use accesskit::{Action, ActionRequest, TreeUpdate};
use accesskit_winit::{
    Adapter, Event as AccessibilityEvent, WindowEvent as AccessibilityWindowEvent,
};
use paint::PaintBackend;
use paint_wgpu::WgpuBackend;
use ui::Window;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window as WinitWindow, WindowId};

/// How the shell presents the app window.
pub struct RunConfig {
    /// The window title.
    pub title: String,
}

impl Default for RunConfig {
    fn default() -> Self {
        RunConfig {
            title: "weber app".to_string(),
        }
    }
}

impl RunConfig {
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }
}

struct Shell {
    window: Window,
    window_handle: Option<Arc<WinitWindow>>,
    backend: Option<WgpuBackend>,
    mapper: ui::winit::WinitMapper,
    ime_target: Option<ui::NodeId>,
    accessibility: Option<Adapter>,
    accessibility_active: bool,
    accessibility_tree: Option<TreeUpdate>,
    proxy: EventLoopProxy<AccessibilityEvent>,
    title: String,
}

impl Shell {
    /// Map a winit event batch through the engine and deliver.
    fn handle_winit(&mut self, event: &WindowEvent) {
        if matches!(event, WindowEvent::Ime(_)) && self.ime_target.is_none() {
            return;
        }
        let scale = self.window_handle.as_ref().unwrap().scale_factor();
        let focused = self.window.active_element();
        let events = {
            let window = &mut self.window;
            self.mapper
                .map_event(event, scale, focused, &mut |p| window.hit_test(p))
        };
        for ev in events {
            self.window.dispatch(ev);
        }
        self.window.pump();
        self.sync_ime();
        if let Some(w) = &self.window_handle {
            w.request_redraw();
        }
    }

    fn sync_ime(&mut self) {
        let Some(handle) = &self.window_handle else {
            return;
        };
        let target = self.window.active_element();
        let dom = self.window.document().dom();
        let editable = dom.element(target).is_some_and(|element| {
            if element.attr("readonly").is_some()
                || element.attr("disabled").is_some()
                || dom.is_inert(target)
            {
                return false;
            }
            match element.tag.as_str() {
                "textarea" => true,
                "input" => !matches!(
                    element
                        .attr("type")
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .as_str(),
                    "checkbox" | "radio" | "submit" | "reset" | "button" | "image" | "hidden"
                ),
                _ => false,
            }
        });
        let next = editable.then_some(target);
        if self.ime_target != next {
            for event in self.mapper.cancel_composition() {
                self.window.dispatch(event);
            }
            if self.ime_target.is_some() {
                handle.set_ime_allowed(false);
            }
            self.ime_target = next;
            if next.is_some() {
                handle.set_ime_allowed(true);
            }
        }
        if editable {
            let viewport = self.window.viewport();
            let document = self.window.document();
            let caret = document.caret().map(|(point, _)| point);
            let layout = document.layout_tree(viewport);
            let area = caret
                .and_then(|point| caret_area(layout, point))
                .or_else(|| field_area(layout, target));
            if let Some((x, y, height)) = area {
                handle
                    .set_ime_cursor_area(LogicalPosition::new(x, y), LogicalSize::new(1.0, height));
            }
        }
    }

    fn update_accessibility(&mut self) {
        if !self.accessibility_active {
            return;
        }
        let Some(handle) = &self.window_handle else {
            return;
        };
        let tree =
            crate::accessibility::snapshot(&mut self.window, &self.title, handle.scale_factor());
        if self.accessibility_tree.as_ref() != Some(&tree) {
            if let Some(adapter) = &mut self.accessibility {
                adapter.update_if_active(|| tree.clone());
            }
            self.accessibility_tree = Some(tree);
        }
    }

    fn accessibility_action(&mut self, request: ActionRequest) {
        let published = self.accessibility_tree.as_ref().is_some_and(|tree| {
            request.target_tree == tree.tree_id
                && tree.nodes.iter().any(|(id, node)| {
                    *id == request.target_node && node.supports_action(request.action)
                })
        });
        if !published {
            return;
        }
        let target = ui::NodeId(request.target_node.0 as u32);
        if !self.window.document().is_connected(target)
            || self.window.document().dom().is_inert(target)
        {
            return;
        }
        match request.action {
            Action::Focus => {
                self.window.focus(target);
                let viewport = self.window.viewport();
                self.window.document().scroll_into_view(target, viewport);
            }
            Action::Click => self.window.dispatch(ui::Event::Click(ui::MouseData {
                target: Some(target),
                x: 0.0,
                y: 0.0,
                button: ui::MouseButton::Left,
                buttons: 0,
                modifiers: ui::Modifiers::NONE,
                detail: 0,
                related_target: None,
            })),
            _ => return,
        }
        self.window.pump();
        self.sync_ime();
        if let Some(handle) = &self.window_handle {
            handle.request_redraw();
        }
    }
}

fn caret_area(layout: &ui::layout::LayoutBox, point: ui::TextPoint) -> Option<(f32, f32, f32)> {
    if layout
        .text
        .as_ref()
        .is_some_and(|text| text.node == point.node)
    {
        let (start, end) = ui::layout::run_range(layout);
        if (start..=end).contains(&point.offset) {
            return Some((
                ui::layout::run_caret_x(layout, point.offset),
                layout.y,
                layout.height,
            ));
        }
    }
    layout
        .children
        .iter()
        .find_map(|child| caret_area(child, point))
}

fn field_area(layout: &ui::layout::LayoutBox, target: ui::NodeId) -> Option<(f32, f32, f32)> {
    if layout.node == Some(target) {
        return Some((layout.x, layout.y, layout.height));
    }
    layout
        .children
        .iter()
        .find_map(|child| field_area(child, target))
}

impl ApplicationHandler<AccessibilityEvent> for Shell {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window_handle.is_some() {
            return;
        }
        let window = Arc::new(
            event_loop
                .create_window(
                    WinitWindow::default_attributes()
                        .with_title(&self.title)
                        .with_visible(false),
                )
                .expect("create window"),
        );
        let (w, h) = {
            let s = window.inner_size();
            (s.width, s.height)
        };
        let scale = window.scale_factor();
        let mut backend = WgpuBackend::new(window.clone(), w, h);
        backend.set_scale_factor(scale as f32);
        self.backend = Some(backend);
        self.window
            .set_viewport(w as f32 / scale as f32, h as f32 / scale as f32);
        self.accessibility = Some(Adapter::with_event_loop_proxy(
            event_loop,
            &window,
            self.proxy.clone(),
        ));
        window.set_visible(true);
        self.window_handle = Some(window);
        self.window.pump();
        self.sync_ime();
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: AccessibilityEvent) {
        if self
            .window_handle
            .as_ref()
            .is_some_and(|window| window.id() == event.window_id)
        {
            match event.window_event {
                AccessibilityWindowEvent::InitialTreeRequested => {
                    self.accessibility_active = true;
                    self.accessibility_tree = None;
                    self.update_accessibility();
                }
                AccessibilityWindowEvent::ActionRequested(request) => {
                    self.accessibility_action(request)
                }
                AccessibilityWindowEvent::AccessibilityDeactivated => {
                    self.accessibility_active = false;
                    self.accessibility_tree = None;
                }
            }
        }
    }

    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        // A timer deadline was reached (the wait-until from
        // `about_to_wait`): run the engine's tasks and repaint.
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            self.window.pump();
            self.sync_ime();
            if let Some(w) = &self.window_handle {
                w.request_redraw();
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Sleep until the next timer is due (caret blink, app
        // timeouts); with none pending, sleep until input arrives.
        match self.window.next_deadline() {
            Some(deadline) => event_loop.set_control_flow(ControlFlow::WaitUntil(deadline)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        // EGL can still use the Wayland display while dropping the backend.
        // Release native resources before winit tears down the event loop.
        drop(self.accessibility.take());
        drop(self.backend.take());
        drop(self.window_handle.take());
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        if let (Some(adapter), Some(handle)) = (&mut self.accessibility, &self.window_handle) {
            adapter.process_event(handle, &event);
        }
        match &event {
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let (Some(backend), Some(handle)) = (&mut self.backend, &self.window_handle) {
                    let size = handle.inner_size();
                    backend.set_scale_factor(*scale_factor as f32);
                    self.window.set_viewport(
                        size.width as f32 / *scale_factor as f32,
                        size.height as f32 / *scale_factor as f32,
                    );
                }
                self.handle_winit(&event);
            }
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(backend) = &mut self.backend {
                    backend.set_viewport(size.width, size.height);
                }
                self.handle_winit(&event);
            }
            WindowEvent::RedrawRequested => {
                let Some(backend) = &mut self.backend else {
                    return;
                };
                let scene = self.window.scene();
                backend.present(scene);
                self.update_accessibility();
                // Keep frames coming while anything animates (CSS
                // transitions/animations, a requestAnimationFrame loop).
                if self.window.wants_frame() {
                    if let Some(w) = &self.window_handle {
                        w.request_redraw();
                    }
                }
            }
            other => {
                self.handle_winit(other);
            }
        }
    }
}

/// Run the app: own the platform event loop until the window closes.
pub fn run(window: Window, config: RunConfig) {
    let event_loop = EventLoop::<AccessibilityEvent>::with_user_event()
        .build()
        .expect("event loop");
    let mut shell = Shell {
        window,
        window_handle: None,
        backend: None,
        mapper: ui::winit::WinitMapper::new(),
        ime_target: None,
        accessibility: None,
        accessibility_active: false,
        accessibility_tree: None,
        proxy: event_loop.create_proxy(),
        title: config.title,
    };
    event_loop.run_app(&mut shell).expect("run");
}
