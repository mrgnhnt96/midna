//! Accessibility nodes. GPUI puts an element in the window's accessibility tree (AccessKit, what
//! VoiceOver reads) when it has an `.id(…)` and a `.role(…)`. `node` gives a control its role, a
//! stable accessibility id and a label in one call, so `slate drive` can find, press and wait for
//! it by name (`slate/midna.slate`). A plain string child isn't a node of its own, so a control
//! names itself here.
use gpui_kit::{Role, SharedString, StatefulInteractiveElement};

pub trait Node: StatefulInteractiveElement + Sized {
    /// The element as a node: what it is, the id a test picks it by (unique on its screen, the
    /// same on every run) and what it says.
    fn node(self, role: Role, id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        self.role(role).accessibility_id(id).aria_label(label)
    }
}

impl<T: StatefulInteractiveElement> Node for T {}
