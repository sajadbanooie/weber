//! One transformed stacking context can reuse its slices of the current scene.
//! Item geometry stays in pre-transform coordinates. Only the common matrix
//! changes, so assembly copies no items and retains no second scene.
use super::{LayoutBox, NodeId, Scene, VisualStyles, style};
use std::ops::Range;

#[derive(Default)]
pub(super) struct Retention {
    pub panel: Option<Panel>,
    pub pending: bool,
    pub assembled_items: u64,
}

pub(super) struct Panel {
    pub node: NodeId,
    parent: paint::Transform,
    rects: Range<usize>,
    texts: Range<usize>,
    images: Range<usize>,
    gradients: Range<usize>,
}

fn simple(lb: &LayoutBox, styles: &VisualStyles, root: bool) -> bool {
    (root || !styles.moving(lb))
        && !super::clips_overflow(lb, styles)
        && lb
            .node
            .and_then(|n| styles.pseudo(n))
            .is_none_or(|p| p.backdrop.is_none())
        && lb.node.and_then(|n| styles.get(n)).is_none_or(|s| {
            !s.has_transform() && s.filter.is_empty() && s.backdrop_filter.is_empty()
        })
        && lb.children.iter().all(|child| simple(child, styles, false))
}

impl Panel {
    pub fn begin(
        lb: &LayoutBox,
        styles: &VisualStyles,
        parent: paint::Transform,
        scene: &Scene,
    ) -> Option<Self> {
        styles
            .effects
            .get(&lb.node?)
            .copied()
            .unwrap_or_default()
            .panel_matrix()?;
        if !simple(lb, styles, true) {
            return None;
        }
        Some(Self {
            node: lb.node?,
            parent,
            rects: scene.rects.len()..0,
            texts: scene.texts.len()..0,
            images: scene.images.len()..0,
            gradients: scene.gradients.len()..0,
        })
    }

    pub fn finish(mut self, scene: &Scene, local: paint::Transform) -> Option<Self> {
        let expected = style::transform_mul(self.parent, local);
        // Reject screen-space clips (including inset shadows) and items
        // painted independently of the context, such as modal backdrops.
        macro_rules! validate {
            ($field:ident) => {{
                self.$field.end = scene.$field.len();
                if scene.$field[self.$field.clone()]
                    .iter()
                    .any(|item| item.clip.is_some() || item.transform != expected)
                {
                    return None;
                }
            }};
        }
        validate!(rects);
        validate!(texts);
        validate!(images);
        validate!(gradients);
        (self.len() > 0).then_some(self)
    }

    fn len(&self) -> usize {
        self.rects.len() + self.texts.len() + self.images.len() + self.gradients.len()
    }

    pub fn assemble(&self, scene: &mut Scene, local: paint::Transform) -> u64 {
        let xf = style::transform_mul(self.parent, local);
        for item in &mut scene.rects[self.rects.clone()] {
            item.transform = xf;
        }
        for item in &mut scene.texts[self.texts.clone()] {
            item.transform = xf;
        }
        for item in &mut scene.images[self.images.clone()] {
            item.transform = xf;
        }
        for item in &mut scene.gradients[self.gradients.clone()] {
            item.transform = xf;
        }
        self.len() as u64
    }
}

// The sole retained entry stores indices into the live Scene. Keep its
// per-document memory bound explicit as the paint vocabulary evolves.
const _: () = assert!(std::mem::size_of::<Retention>() <= 128);
