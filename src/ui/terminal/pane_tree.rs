pub type PaneId = u64;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SplitAxis {
    /// Side by side (left | right).
    Horizontal,
    /// Stacked (top / bottom).
    Vertical,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaneNode {
    Leaf(PaneId),
    Split {
        axis: SplitAxis,
        first: Box<PaneNode>,
        second: Box<PaneNode>,
    },
}

impl PaneNode {
    pub fn leaf(id: PaneId) -> Self {
        Self::Leaf(id)
    }

    pub fn first_leaf(&self) -> PaneId {
        match self {
            Self::Leaf(id) => *id,
            Self::Split { first, .. } => first.first_leaf(),
        }
    }

    pub fn last_leaf(&self) -> PaneId {
        match self {
            Self::Leaf(id) => *id,
            Self::Split { second, .. } => second.last_leaf(),
        }
    }

    pub fn pane_ids(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        self.collect_ids(&mut out);
        out
    }

    fn collect_ids(&self, out: &mut Vec<PaneId>) {
        match self {
            Self::Leaf(id) => out.push(*id),
            Self::Split { first, second, .. } => {
                first.collect_ids(out);
                second.collect_ids(out);
            }
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Leaf(_) => 1,
            Self::Split { first, second, .. } => first.len() + second.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn contains(&self, target: PaneId) -> bool {
        match self {
            Self::Leaf(id) => *id == target,
            Self::Split { first, second, .. } => first.contains(target) || second.contains(target),
        }
    }

    pub fn split(&mut self, target: PaneId, axis: SplitAxis, new_id: PaneId) -> bool {
        match self {
            Self::Leaf(id) if *id == target => {
                let old = *id;
                *self = Self::Split {
                    axis,
                    first: Box::new(Self::Leaf(old)),
                    second: Box::new(Self::Leaf(new_id)),
                };
                true
            }
            Self::Leaf(_) => false,
            Self::Split { first, second, .. } => {
                first.split(target, axis, new_id) || second.split(target, axis, new_id)
            }
        }
    }

    /// Removes `target` from a split tree, collapsing its parent split to the surviving sibling
    /// and returning the fallback pane ID to focus. Returns `None` if `self` is a single leaf.
    pub fn remove(&mut self, target: PaneId) -> Option<PaneId> {
        match self {
            Self::Leaf(_) => None,
            Self::Split { first, second, .. } => {
                if let Self::Leaf(id) = first.as_ref() {
                    if *id == target {
                        let surviving = *second.clone();
                        let next_focus = surviving.first_leaf();
                        *self = surviving;
                        return Some(next_focus);
                    }
                }
                if let Self::Leaf(id) = second.as_ref() {
                    if *id == target {
                        let surviving = *first.clone();
                        let next_focus = surviving.last_leaf();
                        *self = surviving;
                        return Some(next_focus);
                    }
                }
                first
                    .remove(target)
                    .or_else(|| second.remove(target))
            }
        }
    }

    pub fn next_pane(&self, current: PaneId, reverse: bool) -> Option<PaneId> {
        let ids = self.pane_ids();
        if ids.len() <= 1 {
            return ids.first().copied();
        }
        let idx = ids.iter().position(|&id| id == current)?;
        let next_idx = if reverse {
            if idx == 0 {
                ids.len() - 1
            } else {
                idx - 1
            }
        } else {
            (idx + 1) % ids.len()
        };
        Some(ids[next_idx])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_and_removes_nested_panes_preserving_sibling() {
        let mut tree = PaneNode::leaf(1);
        assert_eq!(tree.len(), 1);
        assert!(tree.remove(1).is_none());

        assert!(tree.split(1, SplitAxis::Horizontal, 2));
        assert!(tree.split(2, SplitAxis::Vertical, 3));
        assert_eq!(tree.pane_ids(), vec![1, 2, 3]);
        assert_eq!(tree.len(), 3);

        let fallback = tree.remove(2).expect("removes pane 2");
        assert_eq!(fallback, 3);
        assert_eq!(tree.pane_ids(), vec![1, 3]);

        let fallback = tree.remove(1).expect("removes pane 1");
        assert_eq!(fallback, 3);
        assert_eq!(tree, PaneNode::Leaf(3));
    }

    #[test]
    fn cycles_pane_focus_forward_and_backward() {
        let mut tree = PaneNode::leaf(10);
        assert!(tree.split(10, SplitAxis::Horizontal, 20));
        assert!(tree.split(20, SplitAxis::Vertical, 30));

        assert_eq!(tree.next_pane(10, false), Some(20));
        assert_eq!(tree.next_pane(30, false), Some(10));
        assert_eq!(tree.next_pane(10, true), Some(30));
        assert_eq!(tree.next_pane(20, true), Some(10));
    }
}
