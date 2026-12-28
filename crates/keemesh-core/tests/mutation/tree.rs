//! Random changes of a document as a tree: parts at another place, twice or
//! not at all, other names, other values, other marks.

use crate::{maker::Maker, values, xml::Node};

/// Names of elements, known and unknown ones.
const NAMES: [&str; 46] = [
    "KeePassFile",
    "Meta",
    "Root",
    "Group",
    "Entry",
    "History",
    "UUID",
    "Name",
    "Notes",
    "Title",
    "IconID",
    "CustomIconUUID",
    "Times",
    "CreationTime",
    "LastModificationTime",
    "ExpiryTime",
    "Expires",
    "UsageCount",
    "LocationChanged",
    "String",
    "Key",
    "Value",
    "Binary",
    "Binaries",
    "AutoType",
    "Association",
    "Window",
    "KeystrokeSequence",
    "DefaultSequence",
    "CustomData",
    "Item",
    "CustomIcons",
    "Icon",
    "Data",
    "DeletedObjects",
    "DeletedObject",
    "DeletionTime",
    "Tags",
    "PreviousParentGroup",
    "RecycleBinUUID",
    "MemoryProtection",
    "ProtectTitle",
    "HeaderHash",
    "HistoryMaxItems",
    "New",
    "x:new",
];

const ATTRIBUTES: [&str; 7] = [
    "Protected",
    "Protected",
    "ProtectInMemory",
    "Ref",
    "ID",
    "Compressed",
    "new",
];

fn count(node: &Node) -> usize {
    1 + node.children.iter().map(count).sum::<usize>()
}

/// The node with this number in document order.
fn nth<'a>(node: &'a mut Node, number: &mut usize) -> Option<&'a mut Node> {
    if *number == 0 {
        return Some(node);
    }
    *number -= 1;
    node.children
        .iter_mut()
        .find_map(|child| nth(child, number))
}

fn pick<'a>(dice: &mut Maker, tree: &'a mut Node) -> &'a mut Node {
    let mut number = dice.below(count(tree));
    nth(tree, &mut number).unwrap()
}

/// A node that has children, and the number of one of them.
fn pick_child<'a>(dice: &mut Maker, tree: &'a mut Node) -> Option<(&'a mut Node, usize)> {
    fn parents(node: &Node) -> usize {
        let here = usize::from(!node.children.is_empty());
        here + node.children.iter().map(parents).sum::<usize>()
    }
    fn nth<'a>(node: &'a mut Node, number: &mut usize) -> Option<&'a mut Node> {
        if node.children.is_empty() {
            return None;
        }
        if *number == 0 {
            return Some(node);
        }
        *number -= 1;
        node.children
            .iter_mut()
            .find_map(|child| nth(child, number))
    }
    let mut number = dice.below(parents(tree).max(1));
    let parent = nth(tree, &mut number)?;
    let child = dice.below(parent.children.len());
    Some((parent, child))
}

/// Changes one to six places.
pub(crate) fn change(dice: &mut Maker, tree: &mut Node) {
    for _ in 0..=dice.below(6) {
        change_once(dice, tree);
    }
}

fn insert(dice: &mut Maker, tree: &mut Node, node: Node) {
    let place = pick(dice, tree);
    let at = dice.below(place.children.len() + 1);
    place.children.insert(at, node);
}

fn change_once(dice: &mut Maker, tree: &mut Node) {
    match dice.below(17) {
        0 | 1 => {
            if let Some((parent, child)) = pick_child(dice, tree) {
                parent.children.remove(child);
            }
        }
        2 | 3 => {
            if let Some((parent, child)) = pick_child(dice, tree) {
                let twin = parent.children[child].clone();
                parent.children.insert(child, twin);
            }
        }
        4 => {
            if let Some((parent, child)) = pick_child(dice, tree) {
                let node = parent.children.remove(child);
                insert(dice, tree, node);
            }
        }
        5 => {
            let node = pick(dice, tree).clone();
            // A tree that doubles again and again becomes too large.
            if count(&node) < 2000 {
                insert(dice, tree, node);
            }
        }
        6..10 => {
            let text = values::text(dice);
            pick(dice, tree).text = text;
        }
        10 => {
            let text = pick(dice, tree).text.clone();
            pick(dice, tree).text = text;
        }
        11 => {
            let name = dice.one_of(&NAMES);
            pick(dice, tree).name = name.into();
        }
        12 | 13 => change_attribute(dice, tree),
        14 => {
            let times = dice.below(300);
            if let Some((parent, child)) = pick_child(dice, tree) {
                let node = parent.children[child].clone();
                if count(&node) * times < 5000 {
                    let many = std::iter::repeat_n(node, times);
                    parent.children.splice(child..child, many);
                }
            }
        }
        15 => {
            // Groups in groups, up to more than is allowed.
            let depth = dice.below(300);
            if let Some((parent, child)) = pick_child(dice, tree) {
                let name = parent.name.clone();
                let mut node = parent.children.remove(child);
                for _ in 0..depth {
                    node = Node {
                        name: name.clone(),
                        children: vec![node],
                        ..Node::default()
                    };
                }
                parent.children.push(node);
            }
        }
        _ => {
            let node = pick(dice, tree);
            if dice.once_in(4) {
                node.children.clear();
            } else if node.children.len() > 1 {
                let by = dice.below(node.children.len());
                node.children.rotate_left(by);
            }
        }
    }
}

fn change_attribute(dice: &mut Maker, tree: &mut Node) {
    let name = dice.one_of(&ATTRIBUTES);
    let value = match dice.below(4) {
        0 => values::number(dice),
        1 => values::text(dice),
        2 => "False".into(),
        _ => "True".into(),
    };
    let node = pick(dice, tree);
    let is_there = node.attrs.iter().any(|(other, _)| other == name);
    node.attrs.retain(|(other, _)| other != name);
    // An attribute that is there is taken away half of the time.
    if !is_there || dice.once_in(2) {
        node.attrs.push((name.into(), value));
    }
}
