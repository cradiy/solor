use solor::NodeId;

#[derive(Default)]
pub(super) struct Hover {
    pub(super) target: Option<NodeId>,
}

impl Hover {
    pub(super) fn update(&mut self, target: Option<NodeId>) -> Option<[(Option<NodeId>, bool); 2]> {
        (self.target != target).then(|| {
            let previous = std::mem::replace(&mut self.target, target);
            [(previous, false), (target, true)]
        })
    }
}
