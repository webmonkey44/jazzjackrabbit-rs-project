//! The actor collision tree (Jazz2/Collisions: `DynamicTree`, `DynamicTreeBroadPhase`, from Box2D).
//!
//! Which actors a query or `UpdatePairs()` reports, and in which order, depends on the shape of the tree:
//! the node pool and free list, the insertion cost heuristic and the rotations of `Balance()`. All of it
//! follows the C++ step for step, node indices included, so the order is the same.

use crate::actors::{cmax, cmin, Vec2};
use crate::tiles::Aabb;

pub const NULL_NODE: i32 = -1;
pub const AABB_EXTENSION: f32 = 0.1;
pub const AABB_MULTIPLIER: f32 = 4.0;
const DEFAULT_NODE_CAPACITY: i32 = 128;
const DEFAULT_MOVE_CAPACITY: usize = 64;

#[derive(Clone, Copy, Debug)]
struct TreeNode {
    aabb: Aabb,
    user_data: u32,
    /// `Parent` or, in the free list, `Next`
    parent: i32,
    child1: i32,
    child2: i32,
    height: i32,
    moved: bool,
}

impl TreeNode {
    fn is_leaf(&self) -> bool {
        self.child1 == NULL_NODE
    }
}

const ZERO: Aabb = Aabb { l: 0.0, t: 0.0, r: 0.0, b: 0.0 };

fn perimeter(a: &Aabb) -> f32 {
    let wx = a.r - a.l;
    let wy = a.b - a.t;
    2.0 * (wx + wy)
}

fn combine(a: &Aabb, b: &Aabb) -> Aabb {
    Aabb { l: cmin(a.l, b.l), t: cmin(a.t, b.t), r: cmax(a.r, b.r), b: cmax(a.b, b.b) }
}

fn contains(a: &Aabb, b: &Aabb) -> bool {
    a.l <= b.l && a.t <= b.t && b.r <= a.r && b.b <= a.b
}

fn overlaps(a: &Aabb, b: &Aabb) -> bool {
    a.l <= b.r && a.t <= b.b && a.r >= b.l && a.b >= b.t
}

/// `DynamicTree`
#[derive(Clone, Debug)]
pub struct DynamicTree {
    root: i32,
    nodes: Vec<TreeNode>,
    node_count: i32,
    free_list: i32,
    insertion_count: i32,
}

impl Default for DynamicTree {
    fn default() -> Self {
        Self::new()
    }
}

impl DynamicTree {
    pub fn new() -> Self {
        let mut t = DynamicTree { root: NULL_NODE, nodes: Vec::new(), node_count: 0, free_list: 0, insertion_count: 0 };
        t.grow(DEFAULT_NODE_CAPACITY as usize);
        t
    }

    /// The new nodes `from..cap` linked into the free list
    fn grow(&mut self, cap: usize) {
        let from = self.nodes.len();
        let blank = TreeNode { aabb: ZERO, user_data: 0, parent: NULL_NODE, child1: NULL_NODE, child2: NULL_NODE, height: -1, moved: false };
        self.nodes.resize(cap, blank);
        for i in from..cap - 1 {
            self.nodes[i].parent = i as i32 + 1;
            self.nodes[i].height = -1;
        }
        self.nodes[cap - 1].parent = NULL_NODE;
        self.nodes[cap - 1].height = -1;
        self.free_list = from as i32;
    }

    fn n(&mut self, i: i32) -> &mut TreeNode {
        &mut self.nodes[i as usize]
    }

    fn allocate_node(&mut self) -> i32 {
        if self.free_list == NULL_NODE {
            // (the pool is full here: nodeCount == capacity)
            let cap = self.nodes.len() * 2;
            self.grow(cap);
        }
        let id = self.free_list;
        let n = self.n(id);
        let next = n.parent;
        n.parent = NULL_NODE;
        n.child1 = NULL_NODE;
        n.child2 = NULL_NODE;
        n.height = 0;
        n.user_data = 0;
        n.moved = false;
        self.free_list = next;
        self.node_count += 1;
        id
    }

    fn free_node(&mut self, id: i32) {
        let fl = self.free_list;
        let n = self.n(id);
        n.parent = fl;
        n.height = -1;
        self.free_list = id;
        self.node_count -= 1;
    }

    /// `CreateProxy()`: a leaf for `aabb` (fattened)
    pub fn create_proxy(&mut self, aabb: &Aabb, user_data: u32) -> i32 {
        let id = self.allocate_node();
        let n = self.n(id);
        n.aabb = Aabb { l: aabb.l - AABB_EXTENSION, t: aabb.t - AABB_EXTENSION, r: aabb.r + AABB_EXTENSION, b: aabb.b + AABB_EXTENSION };
        n.user_data = user_data;
        n.height = 0;
        n.moved = true;
        self.insert_leaf(id);
        id
    }

    pub fn destroy_proxy(&mut self, id: i32) {
        self.remove_leaf(id);
        self.free_node(id);
    }

    /// `MoveProxy()`: re-inserted only when the box left its fat box (or that is now far too big)
    pub fn move_proxy(&mut self, id: i32, aabb: &Aabb, displacement: Vec2) -> bool {
        let mut fat = Aabb { l: aabb.l - AABB_EXTENSION, t: aabb.t - AABB_EXTENSION, r: aabb.r + AABB_EXTENSION, b: aabb.b + AABB_EXTENSION };
        let d = Vec2::new(AABB_MULTIPLIER * displacement.x, AABB_MULTIPLIER * displacement.y);
        if d.x < 0.0 {
            fat.l += d.x;
        } else {
            fat.r += d.x;
        }
        if d.y < 0.0 {
            fat.t += d.y;
        } else {
            fat.b += d.y;
        }
        let tree_aabb = self.nodes[id as usize].aabb;
        if contains(&tree_aabb, aabb) {
            let huge = Aabb {
                l: fat.l - 4.0 * AABB_EXTENSION,
                t: fat.t - 4.0 * AABB_EXTENSION,
                r: fat.r + 4.0 * AABB_EXTENSION,
                b: fat.b + 4.0 * AABB_EXTENSION,
            };
            if contains(&huge, &tree_aabb) {
                return false;
            }
        }
        self.remove_leaf(id);
        self.n(id).aabb = fat;
        self.insert_leaf(id);
        self.n(id).moved = true;
        true
    }

    pub fn user_data(&self, id: i32) -> u32 {
        self.nodes[id as usize].user_data
    }
    pub fn was_moved(&self, id: i32) -> bool {
        self.nodes[id as usize].moved
    }
    pub fn clear_moved(&mut self, id: i32) {
        self.n(id).moved = false;
    }
    pub fn fat_aabb(&self, id: i32) -> &Aabb {
        &self.nodes[id as usize].aabb
    }

    /// `Query()`: every leaf whose fat box overlaps `aabb`, until the callback returns `false`
    pub fn query(&self, aabb: &Aabb, mut callback: impl FnMut(i32) -> bool) {
        let mut stack: Vec<i32> = Vec::with_capacity(256);
        stack.push(self.root);
        while let Some(id) = stack.pop() {
            if id == NULL_NODE {
                continue;
            }
            let node = &self.nodes[id as usize];
            if overlaps(&node.aabb, aabb) {
                if node.is_leaf() {
                    if !callback(id) {
                        return;
                    }
                } else {
                    stack.push(node.child1);
                    stack.push(node.child2);
                }
            }
        }
    }

    /// One step of `Query()` that keeps its stack between steps, so the tree may change in between: the C++
    /// query runs its callback inside the walk, and a callback that adds actors changes the tree it walks
    /// (a node visited twice, or one missed, as there). Start with `stack = vec![root]`.
    pub fn query_next(&self, aabb: &Aabb, stack: &mut Vec<i32>) -> Option<i32> {
        while let Some(id) = stack.pop() {
            if id == NULL_NODE {
                continue;
            }
            let node = &self.nodes[id as usize];
            if overlaps(&node.aabb, aabb) {
                if node.is_leaf() {
                    return Some(id);
                }
                stack.push(node.child1);
                stack.push(node.child2);
            }
        }
        None
    }

    pub fn root(&self) -> i32 {
        self.root
    }

    fn insert_leaf(&mut self, leaf: i32) {
        self.insertion_count += 1;
        if self.root == NULL_NODE {
            self.root = leaf;
            self.n(leaf).parent = NULL_NODE;
            return;
        }
        // The best sibling, by the surface area heuristic
        let leaf_aabb = self.nodes[leaf as usize].aabb;
        let mut index = self.root;
        while !self.nodes[index as usize].is_leaf() {
            let node = self.nodes[index as usize];
            let (child1, child2) = (node.child1, node.child2);
            let area = perimeter(&node.aabb);
            let combined_area = perimeter(&combine(&node.aabb, &leaf_aabb));
            let cost = 2.0 * combined_area;
            let inheritance_cost = 2.0 * (combined_area - area);
            let child_cost = |c: &TreeNode| {
                let aabb = combine(&leaf_aabb, &c.aabb);
                if c.is_leaf() {
                    perimeter(&aabb) + inheritance_cost
                } else {
                    let old_area = perimeter(&c.aabb);
                    let new_area = perimeter(&aabb);
                    (new_area - old_area) + inheritance_cost
                }
            };
            let cost1 = child_cost(&self.nodes[child1 as usize]);
            let cost2 = child_cost(&self.nodes[child2 as usize]);
            if cost < cost1 && cost < cost2 {
                break;
            }
            index = if cost1 < cost2 { child1 } else { child2 };
        }

        let sibling = index;
        let old_parent = self.nodes[sibling as usize].parent;
        let new_parent = self.allocate_node();
        let sib = self.nodes[sibling as usize];
        let np = self.n(new_parent);
        np.parent = old_parent;
        np.user_data = 0;
        np.aabb = combine(&leaf_aabb, &sib.aabb);
        np.height = sib.height + 1;
        if old_parent != NULL_NODE {
            if self.nodes[old_parent as usize].child1 == sibling {
                self.n(old_parent).child1 = new_parent;
            } else {
                self.n(old_parent).child2 = new_parent;
            }
        } else {
            self.root = new_parent;
        }
        self.n(new_parent).child1 = sibling;
        self.n(new_parent).child2 = leaf;
        self.n(sibling).parent = new_parent;
        self.n(leaf).parent = new_parent;

        // Back up the tree: heights and boxes
        let mut index = self.nodes[leaf as usize].parent;
        while index != NULL_NODE {
            index = self.balance(index);
            self.refit(index);
            index = self.nodes[index as usize].parent;
        }
    }

    /// The node's height and box from its children
    fn refit(&mut self, index: i32) {
        let node = self.nodes[index as usize];
        let (c1, c2) = (self.nodes[node.child1 as usize], self.nodes[node.child2 as usize]);
        let n = self.n(index);
        n.height = 1 + c1.height.max(c2.height);
        n.aabb = combine(&c1.aabb, &c2.aabb);
    }

    fn remove_leaf(&mut self, leaf: i32) {
        if leaf == self.root {
            self.root = NULL_NODE;
            return;
        }
        let parent = self.nodes[leaf as usize].parent;
        let grand_parent = self.nodes[parent as usize].parent;
        let sibling = if self.nodes[parent as usize].child1 == leaf { self.nodes[parent as usize].child2 } else { self.nodes[parent as usize].child1 };
        if grand_parent != NULL_NODE {
            if self.nodes[grand_parent as usize].child1 == parent {
                self.n(grand_parent).child1 = sibling;
            } else {
                self.n(grand_parent).child2 = sibling;
            }
            self.n(sibling).parent = grand_parent;
            self.free_node(parent);
            let mut index = grand_parent;
            while index != NULL_NODE {
                index = self.balance(index);
                self.refit(index);
                index = self.nodes[index as usize].parent;
            }
        } else {
            self.root = sibling;
            self.n(sibling).parent = NULL_NODE;
            self.free_node(parent);
        }
    }

    /// `Balance()`: a left or right rotation when the children's heights differ by more than one
    fn balance(&mut self, ia: i32) -> i32 {
        let a = self.nodes[ia as usize];
        if a.is_leaf() || a.height < 2 {
            return ia;
        }
        let (ib, ic) = (a.child1, a.child2);
        let b = self.nodes[ib as usize];
        let c = self.nodes[ic as usize];
        let balance = c.height - b.height;

        if balance > 1 {
            // C up
            let (i_f, ig) = (c.child1, c.child2);
            let (f, g) = (self.nodes[i_f as usize], self.nodes[ig as usize]);
            let a_parent = a.parent;
            self.n(ic).child1 = ia;
            self.n(ic).parent = a_parent;
            self.n(ia).parent = ic;
            if a_parent != NULL_NODE {
                if self.nodes[a_parent as usize].child1 == ia {
                    self.n(a_parent).child1 = ic;
                } else {
                    self.n(a_parent).child2 = ic;
                }
            } else {
                self.root = ic;
            }
            let (keep, keep_node, give, give_node) = if f.height > g.height { (i_f, f, ig, g) } else { (ig, g, i_f, f) };
            self.n(ic).child2 = keep;
            self.n(ia).child2 = give;
            self.n(give).parent = ia;
            let a_aabb = combine(&b.aabb, &give_node.aabb);
            let a_height = 1 + b.height.max(give_node.height);
            self.n(ia).aabb = a_aabb;
            self.n(ic).aabb = combine(&a_aabb, &keep_node.aabb);
            self.n(ia).height = a_height;
            self.n(ic).height = 1 + a_height.max(keep_node.height);
            return ic;
        }

        if balance < -1 {
            // B up
            let (id, ie) = (b.child1, b.child2);
            let (d, e) = (self.nodes[id as usize], self.nodes[ie as usize]);
            let a_parent = a.parent;
            self.n(ib).child1 = ia;
            self.n(ib).parent = a_parent;
            self.n(ia).parent = ib;
            if a_parent != NULL_NODE {
                if self.nodes[a_parent as usize].child1 == ia {
                    self.n(a_parent).child1 = ib;
                } else {
                    self.n(a_parent).child2 = ib;
                }
            } else {
                self.root = ib;
            }
            let (keep, keep_node, give, give_node) = if d.height > e.height { (id, d, ie, e) } else { (ie, e, id, d) };
            self.n(ib).child2 = keep;
            self.n(ia).child1 = give;
            self.n(give).parent = ia;
            let a_aabb = combine(&c.aabb, &give_node.aabb);
            let a_height = 1 + c.height.max(give_node.height);
            self.n(ia).aabb = a_aabb;
            self.n(ib).aabb = combine(&a_aabb, &keep_node.aabb);
            self.n(ia).height = a_height;
            self.n(ib).height = 1 + a_height.max(keep_node.height);
            return ib;
        }
        ia
    }

    /// `GetHeight()`
    pub fn height(&self) -> i32 {
        if self.root == NULL_NODE { 0 } else { self.nodes[self.root as usize].height }
    }

    /// `GetMaxBalance()` (over the whole pool, as the C++ walks it)
    pub fn max_balance(&self) -> i32 {
        let mut max = 0;
        for n in &self.nodes {
            if n.height <= 1 {
                continue;
            }
            let bal = (self.nodes[n.child2 as usize].height - self.nodes[n.child1 as usize].height).abs();
            max = max.max(bal);
        }
        max
    }

    /// `GetAreaRatio()`
    pub fn area_ratio(&self) -> f32 {
        if self.root == NULL_NODE {
            return 0.0;
        }
        let root_area = perimeter(&self.nodes[self.root as usize].aabb);
        let mut total = 0.0f32;
        for n in &self.nodes {
            if n.height < 0 {
                continue;
            }
            total += perimeter(&n.aabb);
        }
        total / root_area
    }
}

/// `DynamicTreeBroadPhase`: the tree plus the proxies moved since the last `UpdatePairs()`
#[derive(Clone, Debug, Default)]
pub struct BroadPhase {
    pub tree: DynamicTree,
    proxy_count: i32,
    move_buffer: Vec<i32>,
    pair_buffer: Vec<(i32, i32)>,
}

impl BroadPhase {
    pub fn new() -> Self {
        BroadPhase { tree: DynamicTree::new(), proxy_count: 0, move_buffer: Vec::with_capacity(DEFAULT_MOVE_CAPACITY), pair_buffer: Vec::new() }
    }

    pub fn create_proxy(&mut self, aabb: &Aabb, user_data: u32) -> i32 {
        let id = self.tree.create_proxy(aabb, user_data);
        self.proxy_count += 1;
        self.move_buffer.push(id);
        id
    }

    pub fn destroy_proxy(&mut self, id: i32) {
        for m in &mut self.move_buffer {
            if *m == id {
                *m = NULL_NODE;
            }
        }
        self.proxy_count -= 1;
        self.tree.destroy_proxy(id);
    }

    /// `MoveProxy()`: buffered whether or not the tree changed (as the C++ does)
    pub fn move_proxy(&mut self, id: i32, aabb: &Aabb, displacement: Vec2) {
        self.tree.move_proxy(id, aabb, displacement);
        self.move_buffer.push(id);
    }

    pub fn touch_proxy(&mut self, id: i32) {
        self.move_buffer.push(id);
    }

    pub fn user_data(&self, id: i32) -> u32 {
        self.tree.user_data(id)
    }
    pub fn fat_aabb(&self, id: i32) -> &Aabb {
        self.tree.fat_aabb(id)
    }
    pub fn proxy_count(&self) -> i32 {
        self.proxy_count
    }

    pub fn query(&self, aabb: &Aabb, callback: impl FnMut(i32) -> bool) {
        self.tree.query(aabb, callback);
    }

    /// See [`DynamicTree::query_next`]
    pub fn query_next(&self, aabb: &Aabb, stack: &mut Vec<i32>) -> Option<i32> {
        self.tree.query_next(aabb, stack)
    }
    pub fn query_root(&self) -> i32 {
        self.tree.root()
    }

    /// `UpdatePairs()`: every pair of overlapping fat boxes with a moved proxy, once, sorted by proxy ids
    pub fn update_pairs(&mut self, mut callback: impl FnMut(u32, u32)) {
        for (a, b) in self.collect_pairs() {
            callback(a, b);
        }
        self.finish_pairs();
    }

    /// The first half of `UpdatePairs()`: the pairs' user data in the order the callback gets them. The
    /// pairs are fixed before any callback runs and no proxy is destroyed while they run, so this is the
    /// same as reading each pair's user data when its callback is due.
    pub fn collect_pairs(&mut self) -> Vec<(u32, u32)> {
        self.pair_buffer.clear();
        for i in 0..self.move_buffer.len() {
            let query_id = self.move_buffer[i];
            if query_id == NULL_NODE {
                continue;
            }
            let fat = *self.tree.fat_aabb(query_id);
            let tree = &self.tree;
            let pairs = &mut self.pair_buffer;
            tree.query(&fat, |id| {
                if id == query_id {
                    return true;
                }
                // both moved: the pair is found from the lower id
                if tree.was_moved(id) && id > query_id {
                    return true;
                }
                pairs.push((id.min(query_id), id.max(query_id)));
                true
            });
        }
        self.pair_buffer.sort_unstable();
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.pair_buffer.len() {
            let p = self.pair_buffer[i];
            out.push((self.tree.user_data(p.0), self.tree.user_data(p.1)));
            i += 1;
            while i < self.pair_buffer.len() && self.pair_buffer[i] == p {
                i += 1;
            }
        }
        out
    }

    /// The second half of `UpdatePairs()`, after the callbacks: the move flags cleared and the buffer
    /// emptied, including the proxies the callbacks created (they are not paired until they move)
    pub fn finish_pairs(&mut self) {
        for i in 0..self.move_buffer.len() {
            let id = self.move_buffer[i];
            if id != NULL_NODE {
                self.tree.clear_moved(id);
            }
        }
        self.move_buffer.clear();
    }
}
