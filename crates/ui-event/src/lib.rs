//! The full input-event surface of the web platform, as plain Rust data.
//!
//! Mirrors the UI Events, Pointer Events, Touch Events, Input Events,
//! Clipboard, Drag & Drop, and CSS Animation/Transition specs. The
//! engine produces these; modules consume them. Each variant's
//! [`Event::bubbles`] reports the spec-correct propagation behavior —
//! actual capture/bubble *dispatch* along the ancestor chain is engine
//! machinery that lands separately.

use dom::NodeId;

use ui_form::FormData;

/// Every input event the framework understands.
#[derive(Clone, Debug)]
pub enum Event {
    // ---- MouseEvent (UI Events spec) -----------------------------------
    Click(MouseData),
    AuxClick(MouseData),
    DblClick(MouseData),
    MouseDown(MouseData),
    MouseUp(MouseData),
    MouseMove(MouseData),
    /// Enter/leave do not bubble and fire only when moving between
    /// elements (not across children) — embedders track the hover chain.
    MouseEnter(MouseData),
    MouseLeave(MouseData),
    MouseOver(MouseData),
    MouseOut(MouseData),
    ContextMenu(MouseData),

    // ---- WheelEvent ------------------------------------------------------
    Wheel(WheelData),

    // ---- KeyboardEvent ---------------------------------------------------
    KeyDown(KeyData),
    KeyUp(KeyData),
    /// Deprecated in the spec, kept for completeness.
    KeyPress(KeyData),

    // ---- FocusEvent ------------------------------------------------------
    /// Focus/blur do not bubble; focusin/focusout do.
    Focus(FocusData),
    Blur(FocusData),
    FocusIn(FocusData),
    FocusOut(FocusData),

    // ---- PointerEvent ----------------------------------------------------
    PointerDown(PointerData),
    PointerUp(PointerData),
    PointerMove(PointerData),
    PointerEnter(PointerData),
    PointerLeave(PointerData),
    PointerOver(PointerData),
    PointerOut(PointerData),
    PointerCancel(PointerData),
    /// `pointercapture`: a node captured pointer `pointer_id`.
    PointerCapture(PointerData),
    /// `lostpointercapture`: a node released pointer `pointer_id`.
    PointerLostCapture(PointerData),

    // ---- TouchEvent ------------------------------------------------------
    TouchStart(TouchData),
    TouchMove(TouchData),
    TouchEnd(TouchData),
    TouchCancel(TouchData),

    // ---- Input Events spec ----------------------------------------------
    BeforeInput(InputData),
    Input(InputData),
    CompositionStart(CompositionData),
    CompositionUpdate(CompositionData),
    CompositionEnd(CompositionData),

    // ---- ClipboardEvent --------------------------------------------------
    Cut(ClipboardData),
    Copy(ClipboardData),
    Paste(ClipboardData),

    // ---- Form events (HTML §4.10) ---------------------------------------
    /// A form is about to be submitted. Bubbling and cancelable; the
    /// payload carries the constructed entry list. There is no network
    /// or navigation: the default action is a no-op.
    Submit(SubmitData),
    /// A form is about to be reset. Bubbling and cancelable; unless
    /// prevented, controls return to their mount-time defaults.
    Reset(ResetData),

    // ---- DragEvent (HTML DnD) -------------------------------------------
    DragStart(DragData),
    Drag(DragData),
    DragEnd(DragData),
    DragEnter(DragData),
    DragOver(DragData),
    DragLeave(DragData),
    Drop(DragData),

    // ---- Custom events -----------------------------------------------------
    /// Component-defined event, dispatched on a host element. Custom
    /// events cross the component boundary: after the host's
    /// component sees it, it continues into the tree that contains
    /// the host (a component's outward channel).
    Custom {
        name: String,
        target: NodeId,
        composed: bool,
        detail: Option<String>,
    },

    // ---- Shadow DOM --------------------------------------------------------
    /// A `<slot>`'s assigned nodes changed (including the initial
    /// assignment). Targeted at the slot; composed (hosts observe
    /// their slots) but does not bubble.
    SlotChange {
        target: NodeId,
    },

    // ---- UIEvent ---------------------------------------------------------
    /// Viewport size changed (targets the document).
    Resize {
        width: f32,
        height: f32,
    },
    /// Element scrolled (does not bubble, per spec).
    Scroll {
        target: NodeId,
    },
    /// Text selection changed inside an element.
    Select {
        target: NodeId,
    },

    // ---- CSS events --------------------------------------------------------
    AnimationStart(AnimationData),
    AnimationEnd(AnimationData),
    AnimationIteration(AnimationData),
    AnimationCancel(AnimationData),
    TransitionStart(TransitionData),
    TransitionEnd(TransitionData),
    TransitionIteration(TransitionData),
    TransitionCancel(TransitionData),
}

impl Event {
    /// Construct `FocusData` for focus events.
    pub fn focus_data(target: NodeId, related: Option<NodeId>) -> FocusData {
        FocusData { target, related }
    }
}

impl Event {
    /// Spec-correct bubbling behavior for this event type.
    pub fn bubbles(&self) -> bool {
        use Event::*;
        match self {
            MouseEnter(_) | MouseLeave(_) => false,
            Focus(_) | Blur(_) => false,
            PointerEnter(_) | PointerLeave(_) => false,
            CompositionStart(_) | CompositionUpdate(_) | CompositionEnd(_) => false,
            Scroll { .. } | Resize { .. } => false,
            // Everything else bubbles: mouse, wheel, key, pointer,
            // touch, input, clipboard, drag, animation, transition.
            _ => true,
        }
    }

    /// Whether the event propagates across shadow boundaries
    /// (UI Events / DOM spec defaults). Custom events carry their
    /// own flag.
    pub fn composed(&self) -> bool {
        use Event::*;
        match self {
            // DOM spec: these do NOT compose.
            Focus(_) | Blur(_) => false,
            Resize { .. } => false,
            CompositionStart(_) | CompositionUpdate(_) | CompositionEnd(_) => false,
            // Submit/reset compose in this engine (a deviation) so a
            // component's `on:submit` handler and reset's default
            // action work for forms inside shadow trees.
            // SlotChange is composed per the shadow DOM spec.
            Custom { composed, .. } => *composed,
            // Mouse, keyboard, pointer, touch, input, clipboard, drag,
            // selection, animation, transition: composed.
            _ => true,
        }
    }

    /// Clone with the target replaced — used for retargeting at
    /// shadow boundaries during propagation.
    pub fn retargeted(&self, new_target: NodeId) -> Event {
        let mut ev = self.clone();
        use Event::*;
        match &mut ev {
            Click(d) | AuxClick(d) | DblClick(d) | MouseDown(d) | MouseUp(d) | MouseMove(d)
            | MouseEnter(d) | MouseLeave(d) | MouseOver(d) | MouseOut(d) | ContextMenu(d) => {
                d.target = Some(new_target);
            }
            Wheel(d) => d.target = Some(new_target),
            KeyDown(d) | KeyUp(d) | KeyPress(d) => d.target = Some(new_target),
            Focus(d) | Blur(d) | FocusIn(d) | FocusOut(d) => d.target = new_target,
            PointerDown(d)
            | PointerUp(d)
            | PointerMove(d)
            | PointerEnter(d)
            | PointerLeave(d)
            | PointerOver(d)
            | PointerOut(d)
            | PointerCancel(d)
            | PointerCapture(d)
            | PointerLostCapture(d) => d.target = Some(new_target),
            TouchStart(d) | TouchMove(d) | TouchEnd(d) | TouchCancel(d) => {
                d.target = Some(new_target)
            }
            BeforeInput(d) | Input(d) => d.target = Some(new_target),
            CompositionStart(d) | CompositionUpdate(d) | CompositionEnd(d) => d.target = new_target,
            Cut(d) | Copy(d) | Paste(d) => d.target = Some(new_target),
            Submit(d) => d.target = new_target,
            Reset(d) => d.target = new_target,
            DragStart(d) | Drag(d) | DragEnd(d) | DragEnter(d) | DragOver(d) | DragLeave(d)
            | Drop(d) => d.target = Some(new_target),
            Resize { .. } => {}
            Scroll { target } | Select { target } => *target = new_target,
            Custom { target, .. } | SlotChange { target } => *target = new_target,
            AnimationStart(d) | AnimationEnd(d) | AnimationIteration(d) | AnimationCancel(d) => {
                d.target = new_target;
            }
            TransitionStart(d)
            | TransitionEnd(d)
            | TransitionIteration(d)
            | TransitionCancel(d) => d.target = new_target,
        }
        ev
    }

    /// The node this event is addressed to, if it has one.
    pub fn target(&self) -> Option<NodeId> {
        use Event::*;
        match self {
            Click(d) | AuxClick(d) | DblClick(d) | MouseDown(d) | MouseUp(d) | MouseMove(d)
            | MouseEnter(d) | MouseLeave(d) | MouseOver(d) | MouseOut(d) | ContextMenu(d) => {
                d.target
            }
            Wheel(d) => d.target,
            KeyDown(d) | KeyUp(d) | KeyPress(d) => d.target,
            Focus(d) | Blur(d) | FocusIn(d) | FocusOut(d) => Some(d.target),
            PointerDown(d)
            | PointerUp(d)
            | PointerMove(d)
            | PointerEnter(d)
            | PointerLeave(d)
            | PointerOver(d)
            | PointerOut(d)
            | PointerCancel(d)
            | PointerCapture(d)
            | PointerLostCapture(d) => d.target,
            TouchStart(d) | TouchMove(d) | TouchEnd(d) | TouchCancel(d) => d.target,
            BeforeInput(d) | Input(d) => d.target,
            CompositionStart(d) | CompositionUpdate(d) | CompositionEnd(d) => Some(d.target),
            Cut(d) | Copy(d) | Paste(d) => d.target,
            Submit(d) => Some(d.target),
            Reset(d) => Some(d.target),
            DragStart(d) | Drag(d) | DragEnd(d) | DragEnter(d) | DragOver(d) | DragLeave(d)
            | Drop(d) => d.target,
            Resize { .. } => None,
            Custom { target, .. } | SlotChange { target } => Some(*target),
            Scroll { target } | Select { target } => Some(*target),
            AnimationStart(d) | AnimationEnd(d) | AnimationIteration(d) | AnimationCancel(d) => {
                Some(d.target)
            }
            TransitionStart(d)
            | TransitionEnd(d)
            | TransitionIteration(d)
            | TransitionCancel(d) => Some(d.target),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

impl Modifiers {
    pub const NONE: Modifiers = Modifiers {
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
    };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    Back,
    Forward,
    Other(u16),
}

#[derive(Clone, Copy, Debug)]
pub struct MouseData {
    pub target: Option<NodeId>,
    pub x: f32,
    pub y: f32,
    pub button: MouseButton,
    /// Bitmask of currently-held buttons, spec-style
    /// (bit 0 left, 1 right, 2 middle, 3 back, 4 forward).
    pub buttons: u16,
    pub modifiers: Modifiers,
    /// Click count (1 for click, 2 for dblclick).
    pub detail: u32,
    /// `MouseEvent.relatedTarget`: for `MouseEnter`/`MouseLeave`,
    /// the node being exited/entered; `None` otherwise.
    pub related_target: Option<NodeId>,
}

impl MouseData {
    /// Center point, as hit-testing expects.
    pub fn point(&self) -> (f32, f32) {
        (self.x, self.y)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeltaMode {
    Pixel,
    Line,
    Page,
}

#[derive(Clone, Copy, Debug)]
pub struct WheelData {
    pub target: Option<NodeId>,
    pub x: f32,
    pub y: f32,
    pub delta_x: f32,
    pub delta_y: f32,
    pub delta_z: f32,
    pub delta_mode: DeltaMode,
    pub modifiers: Modifiers,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyLocation {
    Standard,
    Left,
    Right,
    Numpad,
}

#[derive(Clone, Debug)]
pub struct KeyData {
    /// Focused element; `None` means no focus (per spec the event
    /// would go to the body — embedders should default focus).
    pub target: Option<NodeId>,
    /// `key` per spec: the meaning of the key ("a", "Enter", "ArrowUp").
    pub key: String,
    /// `code` per spec: physical position ("KeyA", "Enter").
    pub code: String,
    pub location: KeyLocation,
    pub modifiers: Modifiers,
    pub repeat: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct FocusData {
    pub target: NodeId,
    /// The element losing/gaining focus, when known.
    pub related: Option<NodeId>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PointerType {
    Mouse,
    Pen,
    Touch,
}

#[derive(Clone, Copy, Debug)]
pub struct PointerData {
    pub target: Option<NodeId>,
    pub pointer_id: i32,
    pub pointer_type: PointerType,
    pub is_primary: bool,
    pub x: f32,
    pub y: f32,
    pub button: MouseButton,
    pub buttons: u16,
    /// 0..=1, for pen/touch; mouse reports 0.5 when pressed.
    pub pressure: f32,
    pub width: f32,
    pub height: f32,
    pub modifiers: Modifiers,
}

#[derive(Clone, Copy, Debug)]
pub struct TouchPoint {
    pub identifier: i32,
    pub x: f32,
    pub y: f32,
    pub radius_x: f32,
    pub radius_y: f32,
    /// 0..=1 contact force.
    pub force: f32,
}

#[derive(Clone, Debug)]
pub struct TouchData {
    pub target: Option<NodeId>,
    /// All active touch points.
    pub touches: Vec<TouchPoint>,
    /// Points that changed in this event.
    pub changed: Vec<TouchPoint>,
    pub modifiers: Modifiers,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum InputKind {
    InsertText,
    InsertCompositionText,
    InsertFromPaste,
    DeleteContentBackward,
    DeleteContentForward,
    DeleteWordBackward,
    HistoryUndo,
    HistoryRedo,
    /// Spec has ~100 inputTypes; open-ended escape hatch.
    Other(String),
}

#[derive(Clone, Debug)]
pub struct InputData {
    pub target: Option<NodeId>,
    pub kind: InputKind,
    /// The text being inserted, when applicable.
    pub data: Option<String>,
    pub is_composing: bool,
}

#[derive(Clone, Debug)]
pub struct CompositionData {
    pub target: NodeId,
    /// Selection within the preedit text, in Unicode scalar offsets.
    pub cursor: Option<(usize, usize)>,
    /// Composition text (empty for CompositionStart).
    pub data: String,
}

#[derive(Clone, Debug)]
pub struct ClipboardData {
    pub target: Option<NodeId>,
    /// Text/plain payload; other MIME types arrive with richer
    /// DataTransfer support later.
    pub text: String,
}

/// The payload of a `Submit` event (`SubmitEvent`).
#[derive(Clone, Debug)]
pub struct SubmitData {
    /// The form being submitted.
    pub target: NodeId,
    /// The submit button that triggered it, when there was one.
    pub submitter: Option<NodeId>,
    /// The form's successful controls, in tree order — the entry list
    /// `new FormData(form)` would produce, plus the submitter's own
    /// name/value when it has one.
    pub data: FormData,
}

/// The payload of a `Reset` event.
#[derive(Clone, Debug)]
pub struct ResetData {
    /// The form being reset.
    pub target: NodeId,
    /// The reset button that triggered it, when there was one.
    pub submitter: Option<NodeId>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DragEffect {
    None,
    Copy,
    Link,
    Move,
}

#[derive(Clone, Debug)]
pub struct DragData {
    pub target: Option<NodeId>,
    pub x: f32,
    pub y: f32,
    /// text/plain payload, if the drag carries one.
    pub text: Option<String>,
    pub drop_effect: DragEffect,
    pub modifiers: Modifiers,
}

#[derive(Clone, Debug)]
pub struct AnimationData {
    pub target: NodeId,
    pub animation_name: String,
    /// Seconds since the animation started.
    pub elapsed: f32,
}

#[derive(Clone, Debug)]
pub struct TransitionData {
    pub target: NodeId,
    pub property_name: String,
    pub elapsed: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mouse(ev: fn(MouseData) -> Event) -> Event {
        ev(MouseData {
            target: None,
            x: 0.0,
            y: 0.0,
            button: MouseButton::Left,
            buttons: 0,
            modifiers: Modifiers::NONE,
            related_target: None,
            detail: 1,
        })
    }

    #[test]
    fn bubbles_matches_spec() {
        // Non-bubbling per spec.
        assert!(!mouse(Event::MouseEnter).bubbles());
        assert!(!mouse(Event::MouseLeave).bubbles());
        assert!(
            !Event::Focus(FocusData {
                target: NodeId(0),
                related: None
            })
            .bubbles()
        );
        assert!(
            !Event::Blur(FocusData {
                target: NodeId(0),
                related: None
            })
            .bubbles()
        );
        assert!(!Event::Scroll { target: NodeId(0) }.bubbles());
        assert!(
            !Event::Resize {
                width: 1.0,
                height: 1.0
            }
            .bubbles()
        );
        assert!(
            !Event::CompositionStart(CompositionData {
                target: NodeId(0),
                cursor: None,
                data: String::new()
            })
            .bubbles()
        );

        // Bubbling per spec.
        assert!(mouse(Event::Click).bubbles());
        assert!(mouse(Event::MouseDown).bubbles());
        assert!(mouse(Event::MouseOver).bubbles());
        assert!(mouse(Event::ContextMenu).bubbles());
        assert!(
            Event::KeyDown(KeyData {
                target: None,
                key: "a".into(),
                code: "KeyA".into(),
                location: KeyLocation::Standard,
                modifiers: Modifiers::NONE,
                repeat: false,
            })
            .bubbles()
        );
        assert!(
            Event::FocusIn(FocusData {
                target: NodeId(0),
                related: None
            })
            .bubbles()
        );
        assert!(
            Event::BeforeInput(InputData {
                target: None,
                kind: InputKind::InsertText,
                data: Some("x".into()),
                is_composing: false,
            })
            .bubbles()
        );
        assert!(
            Event::Paste(ClipboardData {
                target: None,
                text: String::new()
            })
            .bubbles()
        );
        assert!(
            Event::Drop(DragData {
                target: None,
                x: 0.0,
                y: 0.0,
                text: None,
                drop_effect: DragEffect::None,
                modifiers: Modifiers::NONE,
            })
            .bubbles()
        );
    }
}
