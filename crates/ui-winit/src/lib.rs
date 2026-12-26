//! Spec-correct winit → web-event mapping for embedders, behind the
//! `winit` feature. A [`WinitMapper`] holds the input state winit
//! splits across events (cursor position, modifiers, held buttons,
//! press target) and converts [`WindowEvent`]s into framework
//! [`Event`]s — including click synthesis (press+release on the same
//! target fires `Click`; other buttons fire `AuxClick`) and spec
//! `key`/`code` names.

use std::collections::HashMap;

use winit::event::{ElementState, Ime, MouseButton as WinitButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key as WinitKey, ModifiersState, NamedKey, PhysicalKey};

use ui_event::{
    CompositionData, DeltaMode, Event, KeyData, KeyLocation, Modifiers, MouseButton, MouseData,
    WheelData,
};

use dom::NodeId;

/// `key` per spec: named keys use their spec names (winit's
/// `NamedKey` Debug matches, e.g. "Backspace", "ArrowLeft"); space is
/// the single character " " per the spec table.
pub fn key_name(k: &WinitKey) -> String {
    match k {
        WinitKey::Character(c) => c.to_string(),
        WinitKey::Named(NamedKey::Space) => " ".to_string(),
        WinitKey::Named(n) => format!("{n:?}"),
        WinitKey::Unidentified(_) => "Unidentified".into(),
        other => format!("{other:?}"),
    }
}

/// `code` per spec: physical position ("KeyA", "Digit1", "Enter").
pub fn code_name(p: &PhysicalKey) -> String {
    match p {
        PhysicalKey::Code(c) => format!("{c:?}"),
        PhysicalKey::Unidentified(_) => String::new(),
    }
}

pub fn mouse_button(b: WinitButton) -> MouseButton {
    match b {
        WinitButton::Left => MouseButton::Left,
        WinitButton::Right => MouseButton::Right,
        WinitButton::Middle => MouseButton::Middle,
        WinitButton::Back => MouseButton::Back,
        WinitButton::Forward => MouseButton::Forward,
        WinitButton::Other(x) => MouseButton::Other(x),
    }
}

/// Spec button bitmask (bit0 left, 1 right, 2 middle, 3 back, 4 forward).
pub fn button_bit(b: MouseButton) -> u16 {
    match b {
        MouseButton::Left => 1,
        MouseButton::Right => 2,
        MouseButton::Middle => 4,
        MouseButton::Back => 8,
        MouseButton::Forward => 16,
        MouseButton::Other(x) if x < 16 => 1 << x,
        MouseButton::Other(_) => 0,
    }
}

pub fn modifiers(m: ModifiersState) -> Modifiers {
    Modifiers {
        shift: m.shift_key(),
        ctrl: m.control_key(),
        alt: m.alt_key(),
        meta: m.super_key(),
    }
}

/// Converts winit window events to framework events. Feed every
/// `WindowEvent` through [`WinitMapper::map_event`]; dispatch each
/// returned event to the window, then pump once per batch.
#[derive(Default)]
pub struct WinitMapper {
    cursor: (f64, f64),
    scale: f32,
    modifiers: ModifiersState,
    buttons: u16,
    down_targets: HashMap<WinitButton, Option<NodeId>>,
    composition_target: Option<NodeId>,
    preedit_visible: bool,
}

impl WinitMapper {
    pub fn new() -> Self {
        WinitMapper::default()
    }

    /// Map one winit event to zero or more framework events.
    ///
    /// - `scale_factor`: the window's HIDPI scale (physical → CSS px).
    /// - `focused`: the currently focused node (keyboard events target it).
    /// - `hit_test`: resolves a CSS-px point to a (retargeted) target.
    pub fn map_event(
        &mut self,
        event: &WindowEvent,
        scale_factor: f64,
        focused: NodeId,
        hit_test: &mut impl FnMut((f32, f32)) -> Option<NodeId>,
    ) -> Vec<Event> {
        let scale = scale_factor as f32;
        self.scale = scale;
        let logical = |p: (f64, f64)| ((p.0 as f32) / scale, (p.1 as f32) / scale);
        match event {
            WindowEvent::Resized(size) => vec![Event::Resize {
                width: size.width as f32 / scale,
                height: size.height as f32 / scale,
            }],
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers = m.state();
                Vec::new()
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x, position.y);
                let button = if self.buttons & 1 != 0 {
                    MouseButton::Left
                } else {
                    MouseButton::Other(0)
                };
                vec![Event::MouseMove(self.mouse_data(button, hit_test))]
            }
            WindowEvent::MouseInput {
                state,
                button: winit_button,
                ..
            } => {
                let button = mouse_button(*winit_button);
                match state {
                    ElementState::Pressed => {
                        // The bit is set BEFORE the event is built:
                        // mousedown.buttons includes the new button.
                        self.buttons |= button_bit(button);
                        let data = self.mouse_data(button, hit_test);
                        self.down_targets.insert(*winit_button, data.target);
                        vec![Event::MouseDown(data)]
                    }
                    ElementState::Released => {
                        // Cleared before the event: mouseup/click do
                        // not carry the released button.
                        self.buttons &= !button_bit(button);
                        let data = self.mouse_data(button, hit_test);
                        let same_target =
                            self.down_targets.remove(winit_button) == Some(data.target);
                        let mut out = vec![Event::MouseUp(data.clone())];
                        if same_target {
                            out.push(match button {
                                MouseButton::Left => Event::Click(data),
                                _ => Event::AuxClick(data),
                            });
                        }
                        out
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = logical(self.cursor);
                let (delta_x, delta_y, delta_mode) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (*x, *y, DeltaMode::Line),
                    // Pixel deltas are physical px: convert to CSS px.
                    MouseScrollDelta::PixelDelta(p) => {
                        (p.x as f32 / scale, p.y as f32 / scale, DeltaMode::Pixel)
                    }
                };
                vec![Event::Wheel(WheelData {
                    target: hit_test((x, y)),
                    x,
                    y,
                    delta_x,
                    delta_y,
                    delta_z: 0.0,
                    delta_mode,
                    modifiers: modifiers(self.modifiers),
                })]
            }
            WindowEvent::Ime(ime) => self.map_ime(ime, focused),
            WindowEvent::Focused(false) => {
                self.buttons = 0;
                self.down_targets.clear();
                self.cancel_composition()
            }
            WindowEvent::KeyboardInput { .. } if self.preedit_visible => Vec::new(),
            WindowEvent::KeyboardInput { event, .. } => {
                let mut events = self.cancel_composition();
                let data = KeyData {
                    target: Some(focused),
                    key: key_name(&event.logical_key),
                    code: code_name(&event.physical_key),
                    location: KeyLocation::Standard,
                    modifiers: modifiers(self.modifiers),
                    repeat: event.repeat,
                };
                events.push(match event.state {
                    ElementState::Pressed => Event::KeyDown(data),
                    ElementState::Released => Event::KeyUp(data),
                });
                events
            }
            _ => Vec::new(),
        }
    }

    /// Cancel an ongoing preedit when the platform input context moves.
    pub fn cancel_composition(&mut self) -> Vec<Event> {
        self.preedit_visible = false;
        self.composition_target
            .take()
            .map(|target| {
                Event::CompositionEnd(CompositionData {
                    target,
                    data: String::new(),
                    cursor: None,
                })
            })
            .into_iter()
            .collect()
    }

    fn map_ime(&mut self, ime: &Ime, focused: NodeId) -> Vec<Event> {
        let start = || {
            Event::CompositionStart(CompositionData {
                target: focused,
                data: String::new(),
                cursor: None,
            })
        };
        if self
            .composition_target
            .is_some_and(|target| target != focused)
        {
            return self.cancel_composition();
        }
        match ime {
            Ime::Preedit(text, selection) => {
                let mut events = Vec::new();
                if self.composition_target.is_none() {
                    if text.is_empty() {
                        return events;
                    }
                    self.composition_target = Some(focused);
                    events.push(start());
                }
                self.preedit_visible = !text.is_empty();
                let cursor = selection.and_then(|(start, end)| {
                    Some((
                        text.get(..start)?.chars().count(),
                        text.get(..end)?.chars().count(),
                    ))
                });
                events.push(Event::CompositionUpdate(CompositionData {
                    target: focused,
                    data: text.clone(),
                    cursor,
                }));
                events
            }
            Ime::Commit(text) => {
                self.preedit_visible = false;
                let mut events = Vec::new();
                if self.composition_target.take().is_none() {
                    events.push(start());
                }
                events.push(Event::CompositionEnd(CompositionData {
                    target: focused,
                    data: text.clone(),
                    cursor: None,
                }));
                events
            }
            Ime::Disabled => self.cancel_composition(),
            Ime::Enabled => Vec::new(),
        }
    }

    fn mouse_data(
        &self,
        button: MouseButton,
        hit_test: &mut impl FnMut((f32, f32)) -> Option<NodeId>,
    ) -> MouseData {
        // Cursor is stored in physical px; convert with the scale
        // factor recorded by the most recent `map_event` call.
        let (x, y) = (
            self.cursor.0 as f32 / self.scale,
            self.cursor.1 as f32 / self.scale,
        );
        MouseData {
            target: hit_test((x, y)),
            x,
            y,
            button,
            buttons: self.buttons,
            modifiers: modifiers(self.modifiers),
            related_target: None,
            detail: 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_keeps_utf8_preedit_on_the_original_target_until_commit_or_cancel() {
        let mut mapper = WinitMapper::new();
        let target = NodeId(2);
        let mut map =
            |ime, focused| mapper.map_event(&WindowEvent::Ime(ime), 1.0, focused, &mut |_| None);
        let preedit = map(Ime::Preedit("日本".into(), Some((3, 6))), target);
        assert!(matches!(preedit.as_slice(), [
            Event::CompositionStart(start), Event::CompositionUpdate(update)
        ] if start.target == target && update.data == "日本" && update.cursor == Some((1, 2))));
        assert!(matches!(
            map(Ime::Preedit(String::new(), None), target).as_slice(),
            [Event::CompositionUpdate(update)] if update.data.is_empty()
        ));
        assert!(matches!(map(Ime::Commit("日本".into()), target).as_slice(),
            [Event::CompositionEnd(end)] if end.target == target && end.data == "日本"));

        map(Ime::Preedit("ひ".into(), None), target);
        assert!(
            matches!(map(Ime::Commit("ひ".into()), NodeId(3)).as_slice(),
            [Event::CompositionEnd(end)] if end.target == target && end.data.is_empty())
        );
    }

    use winit::event::MouseButton as WB;
    use winit::keyboard::{Key, NamedKey};

    fn press(mapper: &mut WinitMapper, button: WB, target: Option<NodeId>) -> Vec<Event> {
        let mut hit = move |_: (f32, f32)| target;
        mapper.map_event(
            &WindowEvent::MouseInput {
                device_id: winit::event::DeviceId::dummy(),
                state: ElementState::Pressed,
                button,
            },
            1.0,
            NodeId(0),
            &mut hit,
        )
    }

    #[test]
    fn named_keys_map_to_spec_names() {
        assert_eq!(key_name(&Key::Named(NamedKey::Backspace)), "Backspace");
        assert_eq!(key_name(&Key::Named(NamedKey::ArrowLeft)), "ArrowLeft");
        assert_eq!(key_name(&Key::Named(NamedKey::Delete)), "Delete");
        assert_eq!(key_name(&Key::Named(NamedKey::Space)), " ");
        assert_eq!(key_name(&Key::Character("a".into())), "a");
    }

    #[test]
    fn press_release_same_target_synthesizes_click() {
        let mut mapper = WinitMapper::new();
        let t = Some(NodeId(7));
        let down = press(&mut mapper, WB::Left, t);
        assert!(matches!(&down[0], Event::MouseDown(d) if d.target == t));
        let mut hit = move |_: (f32, f32)| t;
        let up = mapper.map_event(
            &WindowEvent::MouseInput {
                device_id: winit::event::DeviceId::dummy(),
                state: ElementState::Released,
                button: WB::Left,
            },
            1.0,
            NodeId(0),
            &mut hit,
        );
        assert!(matches!(&up[0], Event::MouseUp(_)));
        assert!(matches!(&up[1], Event::Click(d) if d.target == t));
    }

    #[test]
    fn buttons_bitmask_follows_the_spec() {
        // mousedown carries the just-pressed button (so the engine's
        // :active tracking sees it); mouseup/click carry it cleared.
        let mut mapper = WinitMapper::new();
        let t = Some(NodeId(7));
        let down = press(&mut mapper, WB::Left, t);
        assert!(matches!(&down[0], Event::MouseDown(d) if d.buttons == 1));
        let mut hit = move |_: (f32, f32)| t;
        let up = mapper.map_event(
            &WindowEvent::MouseInput {
                device_id: winit::event::DeviceId::dummy(),
                state: ElementState::Released,
                button: WB::Left,
            },
            1.0,
            NodeId(0),
            &mut hit,
        );
        assert!(matches!(&up[0], Event::MouseUp(d) if d.buttons == 0));
        assert!(matches!(&up[1], Event::Click(d) if d.buttons == 0));
    }

    #[test]
    fn focus_loss_clears_held_mouse_buttons_and_pending_click() {
        let mut mapper = WinitMapper::new();
        let target = NodeId(7);
        press(&mut mapper, WB::Left, Some(target));
        mapper.map_event(&WindowEvent::Focused(false), 1.0, target, &mut |_| {
            Some(target)
        });
        let moved = mapper.map_event(
            &WindowEvent::CursorMoved {
                device_id: winit::event::DeviceId::dummy(),
                position: winit::dpi::PhysicalPosition::new(40., 20.),
            },
            2.0,
            target,
            &mut |_| Some(target),
        );
        assert!(matches!(moved.as_slice(), [Event::MouseMove(data)]
            if (data.x, data.y, data.buttons) == (20., 10., 0)));
        let up = mapper.map_event(
            &WindowEvent::MouseInput {
                device_id: winit::event::DeviceId::dummy(),
                state: ElementState::Released,
                button: WB::Left,
            },
            1.0,
            target,
            &mut |_| Some(target),
        );
        assert!(matches!(up.as_slice(), [Event::MouseUp(data)] if data.buttons == 0));
    }

    #[test]
    fn release_on_different_target_fires_no_click() {
        let mut mapper = WinitMapper::new();
        press(&mut mapper, WB::Left, Some(NodeId(1)));
        // A right press over the release target must not affect
        // the left button's pending click.
        press(&mut mapper, WB::Right, Some(NodeId(2)));
        let mut hit_count = 0;
        let mut hit = |_: (f32, f32)| {
            hit_count += 1;
            Some(NodeId(2))
        };
        let up = mapper.map_event(
            &WindowEvent::MouseInput {
                device_id: winit::event::DeviceId::dummy(),
                state: ElementState::Released,
                button: WB::Left,
            },
            1.0,
            NodeId(0),
            &mut hit,
        );
        assert_eq!(hit_count, 1);
        assert!(matches!(up.as_slice(), [Event::MouseUp(data)]
            if data.target == Some(NodeId(2)) && data.buttons == 2));
    }

    #[test]
    fn non_primary_buttons_synthesize_auxclick() {
        let mut mapper = WinitMapper::new();
        let t = Some(NodeId(3));
        press(&mut mapper, WB::Right, t);
        let mut hit = move |_: (f32, f32)| t;
        let up = mapper.map_event(
            &WindowEvent::MouseInput {
                device_id: winit::event::DeviceId::dummy(),
                state: ElementState::Released,
                button: WB::Right,
            },
            1.0,
            NodeId(0),
            &mut hit,
        );
        assert!(matches!(&up[1], Event::AuxClick(d) if d.target == t));
    }

    #[test]
    fn resize_converts_physical_to_css() {
        let mut mapper = WinitMapper::new();
        let events = mapper.map_event(
            &WindowEvent::Resized(winit::dpi::PhysicalSize::new(1600, 1200)),
            2.0,
            NodeId(0),
            &mut |_| None,
        );
        assert!(matches!(
            &events[0],
            Event::Resize {
                width: 800.0,
                height: 600.0
            }
        ));
    }

    #[test]
    fn pixel_wheel_deltas_convert_to_css_px() {
        // Touchpad pixel deltas are physical pixels — they must be
        // divided by the scale factor like every other coordinate.
        let mut mapper = WinitMapper::new();
        let events = mapper.map_event(
            &WindowEvent::MouseWheel {
                device_id: winit::event::DeviceId::dummy(),
                delta: winit::event::MouseScrollDelta::PixelDelta(
                    winit::dpi::PhysicalPosition::new(0.0, 100.0),
                ),
                phase: winit::event::TouchPhase::Moved,
            },
            2.0,
            NodeId(0),
            &mut |_| None,
        );
        assert!(
            matches!(&events[0], Event::Wheel(d) if d.delta_y == 50.0 && d.delta_mode == DeltaMode::Pixel)
        );
    }
}
