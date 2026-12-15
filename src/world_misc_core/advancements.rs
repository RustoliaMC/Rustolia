use std::{
    fmt,
    hash::{Hash, Hasher},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum AdvancementType {
    #[default]
    Task,
    Challenge,
    Goal,
}
impl AdvancementType {
    pub fn by_id(id: i32) -> Self {
        match id {
            1 => Self::Challenge,
            2 => Self::Goal,
            _ => Self::Task,
        }
    }
    pub fn name(self) -> &'static str {
        ["task", "challenge", "goal"][self as usize]
    }
    pub fn chat_color(self) -> &'static str {
        if self == Self::Challenge {
            "dark_purple"
        } else {
            "green"
        }
    }
    pub fn toast_key(self) -> String {
        format!("advancements.toast.{}", self.name())
    }
    pub fn announcement<C>(self, player: C, advancement: C) -> (String, [C; 2]) {
        (
            format!("chat.type.advancement.{}", self.name()),
            [player, advancement],
        )
    }
}
pub trait CriterionTriggerInstance<Validator> {
    fn validate(&self, validator: &mut Validator);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayInfo<I, C = String> {
    pub icon: I,
    pub title: C,
    pub description: C,
    pub background: Option<String>,
    pub kind: AdvancementType,
    pub show_toast: bool,
    pub announce_to_chat: bool,
    pub hidden: bool,
}
impl<I, C> DisplayInfo<I, C> {
    pub fn new(icon: I, title: C, description: C) -> Self {
        Self {
            icon,
            title,
            description,
            background: None,
            kind: AdvancementType::Task,
            show_toast: true,
            announce_to_chat: true,
            hidden: false,
        }
    }
    pub fn network_flags(&self) -> i32 {
        i32::from(self.background.is_some())
            | (i32::from(self.show_toast) << 1)
            | (i32::from(self.hidden) << 2)
    }
    pub fn from_network(
        icon: I,
        title: C,
        description: C,
        kind: AdvancementType,
        flags: i32,
        background: Option<String>,
    ) -> Self {
        Self {
            icon,
            title,
            description,
            background: background.filter(|_| flags & 1 != 0),
            kind,
            show_toast: flags & 2 != 0,
            announce_to_chat: false,
            hidden: flags & 4 != 0,
        }
    }
}

/// Registry-aware operations used by the display stream codec.
pub trait DisplayInfoWire {
    type Icon;
    type Component;
    type Error;

    fn write_component(&mut self, value: &Self::Component) -> Result<(), Self::Error>;
    fn read_component(&mut self) -> Result<Self::Component, Self::Error>;
    fn write_icon(&mut self, value: &Self::Icon) -> Result<(), Self::Error>;
    fn read_icon(&mut self) -> Result<Self::Icon, Self::Error>;
    fn write_varint(&mut self, value: i32) -> Result<(), Self::Error>;
    fn read_varint(&mut self) -> Result<i32, Self::Error>;
    fn write_i32(&mut self, value: i32) -> Result<(), Self::Error>;
    fn read_i32(&mut self) -> Result<i32, Self::Error>;
    fn write_identifier(&mut self, value: &str) -> Result<(), Self::Error>;
    fn read_identifier(&mut self) -> Result<String, Self::Error>;
}
impl<I, C> DisplayInfo<I, C> {
    pub fn encode<W: DisplayInfoWire<Icon = I, Component = C>>(
        &self,
        wire: &mut W,
    ) -> Result<(), W::Error> {
        wire.write_component(&self.title)?;
        wire.write_component(&self.description)?;
        wire.write_icon(&self.icon)?;
        wire.write_varint(self.kind as i32)?;
        wire.write_i32(self.network_flags())?;
        if let Some(background) = &self.background {
            wire.write_identifier(background)?;
        }
        Ok(())
    }
    pub fn decode<W: DisplayInfoWire<Icon = I, Component = C>>(
        wire: &mut W,
    ) -> Result<Self, W::Error> {
        let title = wire.read_component()?;
        let description = wire.read_component()?;
        let icon = wire.read_icon()?;
        let frame = AdvancementType::by_id(wire.read_varint()?);
        let flags = wire.read_i32()?;
        let background = if flags & 1 != 0 {
            Some(wire.read_identifier()?)
        } else {
            None
        };
        Ok(Self::from_network(
            icon,
            title,
            description,
            frame,
            flags,
            background,
        ))
    }
}

/// Node indices refer to an arena. Children retain their iteration order for layout.
#[derive(Clone, Debug)]
pub struct AdvancementNode<H> {
    pub id: String,
    pub holder: H,
    pub has_display: bool,
    pub parent: Option<usize>,
    children: Vec<usize>,
    pub x: f32,
    pub y: f32,
}
impl<H> AdvancementNode<H> {
    pub fn new(id: impl Into<String>, holder: H, has_display: bool, parent: Option<usize>) -> Self {
        Self {
            id: id.into(),
            holder,
            has_display,
            parent,
            children: Vec::new(),
            x: 0.0,
            y: 0.0,
        }
    }
    pub fn is_root(&self) -> bool {
        self.parent.is_none()
    }
    pub fn is_task(&self) -> bool {
        self.parent.is_some()
    }
    pub fn children(&self) -> &[usize] {
        &self.children
    }
    pub fn add_child(&mut self, child: usize) {
        if !self.children.contains(&child) {
            self.children.push(child);
        }
    }
    pub fn root(nodes: &[Self], mut node: usize) -> Result<usize, LayoutError> {
        for _ in 0..nodes.len() {
            match nodes.get(node).ok_or(LayoutError::Index(node))?.parent {
                None => return Ok(node),
                Some(parent) => node = parent,
            }
        }
        Err(if nodes.is_empty() {
            LayoutError::Index(node)
        } else {
            LayoutError::CycleOrSharedNode(node)
        })
    }
}
impl<H> PartialEq for AdvancementNode<H> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl<H> Eq for AdvancementNode<H> {}
impl<H> Hash for AdvancementNode<H> {
    fn hash<S: Hasher>(&self, state: &mut S) {
        self.id.hash(state);
    }
}
impl<H> fmt::Display for AdvancementNode<H> {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.id.fmt(output)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutError {
    Index(usize),
    InvisibleRoot,
    CycleOrSharedNode(usize),
    InvalidContour,
}

#[derive(Debug)]
pub struct TreeNodePosition {
    node: usize,
    parent: Option<usize>,
    previous: Option<usize>,
    child_index: usize,
    children: Vec<usize>,
    ancestor: usize,
    default_ancestor: Option<usize>,
    thread: Option<usize>,
    x: usize,
    y: f32,
    modifier: f32,
    change: f32,
    shift: f32,
}
impl TreeNodePosition {
    pub fn run<H>(nodes: &mut [AdvancementNode<H>], root: usize) -> Result<(), LayoutError> {
        if !nodes.get(root).ok_or(LayoutError::Index(root))?.has_display {
            return Err(LayoutError::InvisibleRoot);
        }
        let mut positions: Vec<Self> = Vec::new();
        let mut seen = vec![false; nodes.len()];
        let mut pending = vec![(root, None::<usize>)];
        while let Some((node, parent)) = pending.pop() {
            let source = nodes.get(node).ok_or(LayoutError::Index(node))?;
            if std::mem::replace(&mut seen[node], true) {
                return Err(LayoutError::CycleOrSharedNode(node));
            }
            let parent = if source.has_display {
                let index = positions.len();
                let (previous, child_index, x) = parent.map_or((None, 1, 0), |parent| {
                    let parent = &mut positions[parent];
                    let previous = parent.children.last().copied();
                    parent.children.push(index);
                    (previous, parent.children.len(), parent.x + 1)
                });
                positions.push(Self {
                    node,
                    parent,
                    previous,
                    child_index,
                    children: Vec::new(),
                    ancestor: index,
                    default_ancestor: None,
                    thread: None,
                    x,
                    y: -1.0,
                    modifier: 0.0,
                    change: 0.0,
                    shift: 0.0,
                });
                Some(index)
            } else {
                parent
            };
            pending.extend(source.children.iter().rev().map(|&child| (child, parent)));
        }

        // Postorder events retain left-to-right sibling order during apportionment.
        let mut walk = vec![(0, false)];
        while let Some((index, visited)) = walk.pop() {
            if !visited {
                walk.push((index, true));
                walk.extend(
                    positions[index]
                        .children
                        .iter()
                        .rev()
                        .map(|&child| (child, false)),
                );
                continue;
            }
            Self::first_walk(&mut positions, index)?;
        }

        let mut min = positions[0].y;
        let mut modifiers = vec![0.0; positions.len()];
        for (index, position) in positions.iter_mut().enumerate() {
            let sum = position.parent.map_or(0.0, |parent| modifiers[parent]);
            position.y += sum;
            min = min.min(position.y);
            modifiers[index] = sum + position.modifier;
        }
        for position in positions {
            nodes[position.node].x = position.x as f32;
            nodes[position.node].y = if min < 0.0 {
                position.y + -min
            } else {
                position.y
            };
        }
        Ok(())
    }

    fn first_walk(positions: &mut [Self], index: usize) -> Result<(), LayoutError> {
        let previous_y = positions[index]
            .previous
            .map(|previous| positions[previous].y + 1.0);
        if let Some(&first) = positions[index].children.first() {
            let mut shift = 0.0;
            let mut change = 0.0;
            for child_index in (0..positions[index].children.len()).rev() {
                let child = positions[index].children[child_index];
                let child = &mut positions[child];
                child.y += shift;
                child.modifier += shift;
                change += child.change;
                shift += child.shift + change;
            }
            let last = *positions[index]
                .children
                .last()
                .ok_or(LayoutError::InvalidContour)?;
            let midpoint = (positions[first].y + positions[last].y) / 2.0;
            positions[index].y = previous_y.unwrap_or(midpoint);
            if let Some(y) = previous_y {
                positions[index].modifier = y - midpoint;
            }
        } else {
            positions[index].y = previous_y.unwrap_or(0.0);
        }
        if let Some(parent) = positions[index].parent {
            let ancestor = positions[parent].default_ancestor.unwrap_or(index);
            positions[parent].default_ancestor =
                Some(Self::apportion(positions, index, parent, ancestor)?);
        }
        Ok(())
    }

    fn previous_or_thread(&self) -> Option<usize> {
        self.thread.or_else(|| self.children.first().copied())
    }
    fn next_or_thread(&self) -> Option<usize> {
        self.thread.or_else(|| self.children.last().copied())
    }

    fn apportion(
        nodes: &mut [Self],
        index: usize,
        parent: usize,
        mut ancestor: usize,
    ) -> Result<usize, LayoutError> {
        let Some(mut inner_left) = nodes[index].previous else {
            return Ok(ancestor);
        };
        let mut inner_right = index;
        let mut outer_right = index;
        let mut outer_left = nodes[parent].children[0];
        let mut inner_right_sum = nodes[index].modifier;
        let mut outer_right_sum = inner_right_sum;
        let mut inner_left_sum = nodes[inner_left].modifier;
        let mut outer_left_sum = nodes[outer_left].modifier;

        while let (Some(left), Some(right)) = (
            nodes[inner_left].next_or_thread(),
            nodes[inner_right].previous_or_thread(),
        ) {
            inner_left = left;
            inner_right = right;
            outer_left = nodes[outer_left]
                .previous_or_thread()
                .ok_or(LayoutError::InvalidContour)?;
            outer_right = nodes[outer_right]
                .next_or_thread()
                .ok_or(LayoutError::InvalidContour)?;
            nodes[outer_right].ancestor = index;
            let shift = nodes[left].y + inner_left_sum - (nodes[right].y + inner_right_sum) + 1.0;
            if shift > 0.0 {
                let candidate = nodes[left].ancestor;
                let left = if nodes[candidate].parent == Some(parent) {
                    candidate
                } else {
                    ancestor
                };
                let count = nodes[index].child_index as f32 - nodes[left].child_index as f32;
                if count != 0.0 {
                    nodes[index].change -= shift / count;
                    nodes[left].change += shift / count;
                }
                nodes[index].shift += shift;
                nodes[index].y += shift;
                nodes[index].modifier += shift;
                inner_right_sum += shift;
                outer_right_sum += shift;
            }
            inner_left_sum += nodes[inner_left].modifier;
            inner_right_sum += nodes[inner_right].modifier;
            outer_left_sum += nodes[outer_left].modifier;
            outer_right_sum += nodes[outer_right].modifier;
        }
        if let Some(thread) = nodes[inner_left].next_or_thread()
            && nodes[outer_right].next_or_thread().is_none()
        {
            nodes[outer_right].thread = Some(thread);
            nodes[outer_right].modifier += inner_left_sum - outer_right_sum;
        } else {
            if let Some(thread) = nodes[inner_right].previous_or_thread()
                && nodes[outer_left].previous_or_thread().is_none()
            {
                nodes[outer_left].thread = Some(thread);
                nodes[outer_left].modifier += inner_right_sum - outer_left_sum;
            }
            ancestor = index;
        }
        Ok(ancestor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tidy_tree_flattens_invisible_nodes_and_separates_contours() {
        let parents = [None, Some(0), Some(0), Some(1), Some(1), Some(2), Some(5)];
        let mut nodes: Vec<_> = parents
            .iter()
            .enumerate()
            .map(|(i, &parent)| AdvancementNode::new(i.to_string(), (), i != 5, parent))
            .collect();
        for (i, &parent) in parents.iter().enumerate() {
            if let Some(parent) = parent {
                nodes[parent].add_child(i);
            }
        }
        TreeNodePosition::run(&mut nodes, 0).unwrap();
        assert_eq!(
            nodes
                .iter()
                .map(|node| (node.x, node.y))
                .collect::<Vec<_>>(),
            [
                (0.0, 1.25),
                (1.0, 0.5),
                (1.0, 2.0),
                (2.0, 0.0),
                (2.0, 1.0),
                (0.0, 0.0),
                (2.0, 2.0)
            ]
        );
        nodes[6].add_child(0);
        assert_eq!(
            TreeNodePosition::run(&mut nodes, 0),
            Err(LayoutError::CycleOrSharedNode(0))
        );
        nodes[6].children.clear();
        nodes[6].add_child(20);
        assert_eq!(
            TreeNodePosition::run(&mut nodes, 0),
            Err(LayoutError::Index(20))
        );
    }
}
