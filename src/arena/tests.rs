#[cfg(all(debug_assertions, target_has_atomic = "32"))]
use super::*;

/// Nodes that are plain numbers.
#[cfg(all(debug_assertions, target_has_atomic = "32"))]
#[derive(Debug, Clone, Default)]
struct Numbers;

#[cfg(all(debug_assertions, target_has_atomic = "32"))]
impl Room for () {
    fn room(&self) -> usize {
        0
    }
}

#[cfg(all(debug_assertions, target_has_atomic = "32"))]
impl Storage for Numbers {
    type Node = u32;
    type Text = String;
    type Symbol = [u8];
    type Scratch = ();
}

#[cfg(all(debug_assertions, target_has_atomic = "32"))]
#[test]
#[should_panic(expected = "a node of another graph")]
fn a_node_of_another_graph_is_caught() {
    let mut arenas = [Arena::<Numbers>::default(), Arena::default()];
    let ids = arenas.each_mut().map(|arena| {
        arena.clear();
        arena.push(7)
    });
    assert_eq!(arenas[1].node(ids[1]), &7);
    let _ = arenas[0].node(ids[1]);
}
