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
use winit::window::{Fullscreen, Window as WinitWindow, WindowAttributes, WindowId};

/// How the shell presents the app window.
pub struct RunConfig {
    /// The window title.
    pub title: String,
    /// Initial content width and height in logical pixels. Defaults to the platform size.
    pub initial_size: Option<(u32, u32)>,
    /// Minimum content width and height in logical pixels. Defaults to no app limit.
    pub min_size: Option<(u32, u32)>,
    /// Start in borderless fullscreen. Defaults to false.
    pub fullscreen: bool,
    /// Allow the user to resize the window. Defaults to true.
    pub resizable: bool,
}

impl Default for RunConfig {
    fn default() -> Self {
        RunConfig {
            title: "weber app".to_string(),
            initial_size: None,
            min_size: None,
            fullscreen: false,
            resizable: true,
        }
    }
}

impl RunConfig {
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Request an initial content size in logical pixels.
    pub fn initial_size(mut self, width: u32, height: u32) -> Self {
        self.initial_size = Some((width, height));
        self
    }

    /// Request a minimum content size in logical pixels.
    pub fn min_size(mut self, width: u32, height: u32) -> Self {
        self.min_size = Some((width, height));
        self
    }

    /// Start in borderless fullscreen on the current monitor.
    pub fn fullscreen(mut self, fullscreen: bool) -> Self {
        self.fullscreen = fullscreen;
        self
    }

    /// Allow or prevent interactive resizing by the user.
    pub fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }

    fn window_attributes(&self) -> WindowAttributes {
        let mut attributes = WinitWindow::default_attributes()
            .with_title(&self.title)
            .with_visible(false)
            .with_resizable(self.resizable);
        if let Some((width, height)) = self.initial_size {
            attributes = attributes.with_inner_size(LogicalSize::new(width, height));
        }
        if let Some((width, height)) = self.min_size {
            attributes = attributes.with_min_inner_size(LogicalSize::new(width, height));
        }
        if self.fullscreen {
            attributes = attributes.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        attributes
    }
}

#[derive(Default)]
struct Redraw {
    pending: bool,
}

impl Redraw {
    fn request(&mut self, notify: impl FnOnce()) {
        if !self.pending {
            self.pending = true;
            notify();
        }
    }

    fn begin_frame(&mut self) {
        self.pending = false;
    }
}

struct Shell {
    window: Window,
    window_handle: Option<Arc<WinitWindow>>,
    backend: Option<WgpuBackend>,
    mapper: ui::winit::WinitMapper,
    ime_target: Option<ui::NodeId>,
    redraw: Redraw,
    accessibility: Option<Adapter>,
    accessibility_active: bool,
    accessibility_tree: Option<TreeUpdate>,
    proxy: EventLoopProxy<AccessibilityEvent>,
    config: RunConfig,
}

fn dispatch_winit(
    window: &mut Window,
    mapper: &mut ui::winit::WinitMapper,
    event: &WindowEvent,
    scale: f64,
) {
    if matches!(event, WindowEvent::Focused(false)) {
        window.cancel_drag();
    }
    let capture = match event {
        WindowEvent::CursorMoved { .. } => window.mouse_capture_target(),
        _ => None,
    };
    let events = mapper.map_event(event, scale, window.active_element(), &mut |point| {
        capture.or_else(|| window.hit_test(point))
    });
    for event in events {
        window.dispatch(event);
    }
}

impl Shell {
    /// Map a winit event batch through the engine and deliver.
    fn handle_winit(&mut self, event: &WindowEvent) {
        if matches!(event, WindowEvent::Ime(_)) && self.ime_target.is_none() {
            return;
        }
        let scale = self.window_handle.as_ref().unwrap().scale_factor();
        dispatch_winit(&mut self.window, &mut self.mapper, event, scale);
        self.finish_turn();
    }

    fn finish_turn(&mut self) {
        self.window.pump();
        self.sync_ime();
        self.schedule_redraw();
    }

    fn schedule_redraw(&mut self) {
        if let Some(handle) = &self.window_handle {
            self.redraw.request(|| handle.request_redraw());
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
    }

    // Keep composition and focus synchronous. Reading the caret geometry
    // after each input task would force pending sizing writes through layout.
    fn position_ime(&mut self) {
        if let (Some(handle), Some(target)) = (&self.window_handle, self.ime_target) {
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
        let tree = crate::accessibility::snapshot(
            &mut self.window,
            &self.config.title,
            handle.scale_factor(),
        );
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
        self.finish_turn();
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
                .create_window(self.config.window_attributes())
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
        self.finish_turn();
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
            self.finish_turn();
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
                self.redraw.begin_frame();
                let Some(backend) = &mut self.backend else {
                    return;
                };
                let scene = self.window.scene();
                backend.present(scene);
                self.position_ime();
                self.update_accessibility();
                // Keep frames coming while anything animates (CSS
                // transitions/animations, a requestAnimationFrame loop).
                if self.window.wants_frame() {
                    self.schedule_redraw();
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
        redraw: Redraw::default(),
        accessibility: None,
        accessibility_active: false,
        accessibility_tree: None,
        proxy: event_loop.create_proxy(),
        config,
    };
    event_loop.run_app(&mut shell).expect("run");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use ui::Event;
    use winit::dpi::PhysicalPosition;
    use winit::event::{DeviceId, ElementState, MouseButton};

    #[test]
    fn slider_release_over_button_delivers_mouse_up_then_restores_hover() {
        let mut window = Window::from_html(
            r#"<style>#neighbor:hover { background: red; }</style>
            <input id="range" type="range" value="50" style="display:block;width:240px">
            <button id="neighbor" style="position:absolute;left:300px;top:80px;width:200px;height:40px">Neighbor</button>"#,
        );
        widgets::register_input(&mut window);
        window.pump();
        let range = window.document().by_id("range").unwrap();
        let neighbor = window.document().by_id("neighbor").unwrap();
        let log = Rc::new(RefCell::new(Vec::new()));
        let range_log = Rc::clone(&log);
        window.add_event_listener(range, move |window, event| {
            if let Event::MouseUp(data) = event.event {
                assert_eq!(window.mouse_capture_target(), Some(range));
                assert_eq!((data.x, data.y, data.buttons), (450., 100., 0));
                range_log.borrow_mut().push("range up");
            }
        });
        let button_log = Rc::clone(&log);
        window.add_event_listener(neighbor, move |window, event| {
            let name = match event.event {
                Event::MouseEnter(_) => {
                    assert_eq!(window.mouse_capture_target(), None);
                    "button enter"
                }
                Event::MouseLeave(_) => "button leave",
                Event::MouseMove(_) => "button move",
                Event::MouseUp(_) => "button up",
                Event::Click(_) => "button click",
                _ => return,
            };
            button_log.borrow_mut().push(name);
        });

        let cursor = |x, y| WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(x, y),
        };
        let left = |state| WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state,
            button: MouseButton::Left,
        };
        let mut mapper = ui::winit::WinitMapper::new();
        let turn = |window: &mut Window, mapper: &mut _, event| {
            dispatch_winit(window, mapper, &event, 1.);
            window.pump();
        };
        let button_hovered =
            |w: &mut Window| w.scene().rects.iter().any(|r| r.color == [1., 0., 0., 1.]);

        turn(&mut window, &mut mapper, cursor(60., 14.));
        turn(&mut window, &mut mapper, left(ElementState::Pressed));
        assert_eq!(window.mouse_capture_target(), Some(range));
        turn(&mut window, &mut mapper, cursor(450., 100.));
        assert_eq!(
            window
                .document()
                .dom()
                .element(range)
                .unwrap()
                .attr("value"),
            Some("100")
        );
        assert!(log.borrow().is_empty());
        assert!(!button_hovered(&mut window));

        turn(&mut window, &mut mapper, left(ElementState::Released));
        assert_eq!(window.mouse_capture_target(), None);
        assert_eq!(&*log.borrow(), &["range up", "button enter"]);
        assert!(button_hovered(&mut window));
    }

    #[test]
    fn one_redraw_per_burst_and_animation_can_request_the_next_frame() {
        let mut redraw = Redraw::default();
        let mut requests = 0;
        for _ in 0..100 {
            redraw.request(|| requests += 1);
        }
        assert_eq!(requests, 1);
        redraw.begin_frame();
        redraw.request(|| requests += 1);
        assert_eq!(requests, 2);
    }

    #[test]
    fn default_window_uses_platform_sizing() {
        let attrs = RunConfig::default().window_attributes();
        assert_eq!(attrs.title, "weber app");
        assert!(attrs.inner_size.is_none());
        assert!(attrs.min_inner_size.is_none());
        assert!(attrs.fullscreen.is_none());
        assert!(attrs.resizable);
    }

    #[test]
    fn configured_window_uses_logical_sizes_and_requested_modes() {
        let attrs = RunConfig::default()
            .title("Editor")
            .initial_size(960, 640)
            .min_size(480, 320)
            .fullscreen(true)
            .resizable(false)
            .window_attributes();
        assert_eq!(attrs.title, "Editor");
        assert_eq!(attrs.inner_size, Some(LogicalSize::new(960, 640).into()));
        assert_eq!(
            attrs.min_inner_size,
            Some(LogicalSize::new(480, 320).into())
        );
        assert!(matches!(
            attrs.fullscreen,
            Some(Fullscreen::Borderless(None))
        ));
        assert!(!attrs.resizable);
        assert!(!attrs.visible);
    }
}
