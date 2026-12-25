use super::super::graph::{Graph, Text};
use super::*;

/// A pointer to `int`.
fn pointer(graph: &mut Graph<'_>) -> NodeId {
    let leaf = graph.push(
        Kind::BuiltinType,
        Some(Text::Plain("int")),
        Some(1..2),
        [],
        false,
    );
    graph.push(Kind::PointerType, None, None, [leaf], false)
}

#[test]
fn debug_is_bounded() {
    let mut graph = Graph::new(b"Pi", None);
    let parent = pointer(&mut graph);
    let rendered = alloc::format!("{:?}", graph.node(parent));
    assert!(rendered.contains("PointerType"));
    assert!(rendered.contains("children: 1"));
    assert!(!rendered.contains("BuiltinType"));
}

#[test]
fn a_handle_reads_its_node() {
    let mut graph = Graph::new(b"Pi", None);
    let id = pointer(&mut graph);
    let parent = graph.node(id);
    assert_eq!((parent.text(), parent.span()), (None, None));
    assert_eq!((parent.child_count(), parent.is_leaf()), (1, false));
    assert!(parent.child(1).is_none());
    let leaf = parent.child(0).unwrap();
    assert_eq!((leaf.text(), leaf.span()), (Some("int"), Some(1..2)));
    assert!(leaf.is_leaf());
    assert_eq!(leaf, parent.children().iter().next().unwrap());
    assert_ne!(leaf, parent);
}
