//! `java.util.HashMap` and `HashSet`, ported method for method from JDK 21's `HashMap.java`.
//! Names follow the Java source so the two can be read side by side.

use std::cmp::Ordering;
use std::fmt::{self, Write as _};
use std::ops::{Index, IndexMut};

use crate::JavaHash;

const NIL: usize = usize::MAX;
const TREEIFY_THRESHOLD: usize = 8;
const UNTREEIFY_THRESHOLD: usize = 6;
const MIN_TREEIFY_CAPACITY: usize = 64;
const LEFT: usize = 0;
const RIGHT: usize = 1;

/// `HashMap.Node`, with the fields of `TreeNode` that are meaningful while `tree` is set.
#[derive(Clone, Debug)]
struct Node<K, V> {
    hash: i32,
    key: K,
    value: V,
    next: usize,
    tree: bool,
    red: bool,
    parent: usize,
    child: [usize; 2],
    prev: usize,
}

#[derive(Clone, Debug)]
struct Arena<K, V>(Vec<Option<Node<K, V>>>);

impl<K, V> Index<usize> for Arena<K, V> {
    type Output = Node<K, V>;

    fn index(&self, i: usize) -> &Node<K, V> {
        self.0[i].as_ref().unwrap()
    }
}

impl<K, V> IndexMut<usize> for Arena<K, V> {
    fn index_mut(&mut self, i: usize) -> &mut Node<K, V> {
        self.0[i].as_mut().unwrap()
    }
}

impl<K, V> Arena<K, V> {
    fn root(&self, mut r: usize) -> usize {
        while self[r].parent != NIL {
            r = self[r].parent;
        }
        r
    }

    fn is_red(&self, x: usize) -> bool {
        x != NIL && self[x].red
    }

    fn side_of(&self, parent: usize, child: usize) -> usize {
        usize::from(self[parent].child[LEFT] != child)
    }

    fn connect(&mut self, parent: usize, side: usize, child: usize) {
        self[parent].child[side] = child;
        if child != NIL {
            self[child].parent = parent;
        }
    }

    fn replace_branch(&mut self, root: usize, old: usize, new: usize) -> usize {
        let parent = self[old].parent;
        if parent == NIL {
            if new != NIL {
                self[new].parent = NIL;
            }
            new
        } else {
            self.connect(parent, self.side_of(parent, old), new);
            root
        }
    }

    fn remove_from_tree(&mut self, mut root: usize, removed: usize) -> usize {
        let [left, right] = self[removed].child;
        let replacement = match (left != NIL, right != NIL) {
            (true, true) => {
                let mut successor = right;
                while self[successor].child[LEFT] != NIL {
                    successor = self[successor].child[LEFT];
                }
                let tail = self[successor].child[RIGHT];
                let former_parent = self[successor].parent;
                let successor_was_red = self[successor].red;
                self[successor].red = self[removed].red;
                self[removed].red = successor_was_red;
                root = self.replace_branch(root, removed, successor);
                if successor != right {
                    // The successor's old slot is left of its parent.
                    self.connect(former_parent, LEFT, removed);
                    self.connect(successor, RIGHT, right);
                } else {
                    self.connect(successor, RIGHT, removed);
                }
                self.connect(successor, LEFT, left);
                self.connect(removed, LEFT, NIL);
                self.connect(removed, RIGHT, tail);
                if tail == NIL { removed } else { tail }
            }
            (true, false) => left,
            (false, true) => right,
            (false, false) => removed,
        };
        if replacement != removed {
            root = self.replace_branch(root, removed, replacement);
            if root == replacement {
                self[root].red = false;
            }
        }
        if !self[removed].red {
            root = self.balance_deletion(root, replacement);
        }
        if replacement == removed {
            root = self.replace_branch(root, removed, NIL);
        }
        root
    }

    // Balancing follows the public-domain JSR-166 TreeBin red-black routines.
    fn rotate(&mut self, root: usize, pivot: usize, direction: usize) -> usize {
        let promoted = self[pivot].child[1 - direction];
        let parent = self[pivot].parent;
        self.connect(pivot, 1 - direction, self[promoted].child[direction]);
        self.connect(promoted, direction, pivot);
        if parent == NIL {
            self[promoted].parent = NIL;
            self[promoted].red = false;
            promoted
        } else {
            self.connect(parent, self.side_of(parent, pivot), promoted);
            root
        }
    }

    fn balance_insertion(&mut self, mut root: usize, mut x: usize) -> usize {
        self[x].red = true;
        loop {
            let mut xp = self[x].parent;
            if xp == NIL {
                self[x].red = false;
                return x;
            }
            let mut xpp = self[xp].parent;
            if !self[xp].red || xpp == NIL {
                return root;
            }
            let side = self.side_of(xpp, xp);
            let uncle = self[xpp].child[1 - side];
            if self.is_red(uncle) {
                self[uncle].red = false;
                self[xp].red = false;
                self[xpp].red = true;
                x = xpp;
                continue;
            }
            if x == self[xp].child[1 - side] {
                x = xp;
                root = self.rotate(root, x, side);
                xp = self[x].parent;
                xpp = if xp == NIL { NIL } else { self[xp].parent };
            }
            if xp != NIL {
                self[xp].red = false;
                if xpp != NIL {
                    self[xpp].red = true;
                    root = self.rotate(root, xpp, 1 - side);
                }
            }
        }
    }

    fn balance_deletion(&mut self, mut root: usize, mut x: usize) -> usize {
        loop {
            if x == NIL || x == root {
                return root;
            }
            let mut xp = self[x].parent;
            if xp == NIL {
                self[x].red = false;
                return x;
            }
            if self[x].red {
                self[x].red = false;
                return root;
            }
            let side = self.side_of(xp, x);
            let mut sibling = self[xp].child[1 - side];
            if self.is_red(sibling) {
                self[sibling].red = false;
                self[xp].red = true;
                root = self.rotate(root, xp, side);
                xp = self[x].parent;
                sibling = if xp == NIL { NIL } else { self[xp].child[1 - side] };
            }
            if sibling == NIL {
                x = xp;
                continue;
            }
            let near = self[sibling].child[side];
            let far = self[sibling].child[1 - side];
            if !self.is_red(far) && !self.is_red(near) {
                self[sibling].red = true;
                x = xp;
                continue;
            }
            if !self.is_red(far) {
                if near != NIL {
                    self[near].red = false;
                }
                self[sibling].red = true;
                root = self.rotate(root, sibling, 1 - side);
                xp = self[x].parent;
                sibling = if xp == NIL { NIL } else { self[xp].child[1 - side] };
            }
            if sibling != NIL {
                self[sibling].red = xp != NIL && self[xp].red;
                let far = self[sibling].child[1 - side];
                if far != NIL {
                    self[far].red = false;
                }
            }
            if xp != NIL {
                self[xp].red = false;
                root = self.rotate(root, xp, side);
            }
            x = root;
        }
    }

    /// `untreeify`: the chain order is kept, the nodes stop being tree nodes.
    fn untreeify(&mut self, head: usize) {
        let mut q = head;
        while q != NIL {
            self[q].tree = false;
            q = self[q].next;
        }
    }
}

impl<K: JavaHash, V> Arena<K, V> {
    /// The side of `p` on which a key with this hash belongs. `Equal` means `p` holds the key.
    fn direction(&self, p: usize, hash: i32, key: &K) -> Ordering {
        hash.cmp(&self[p].hash).then_with(|| key.java_cmp(&self[p].key))
    }
}

/// `java.util.HashMap`.
#[derive(Clone, Debug)]
pub struct JavaHashMap<K, V> {
    nodes: Arena<K, V>,
    free: Vec<usize>,
    /// Bucket heads; empty until the first insertion, like Java's lazily allocated table.
    table: Vec<usize>,
    initial_capacity: usize,
    len: usize,
    threshold: usize,
}

impl<K: JavaHash, V> Default for JavaHashMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: JavaHash, V> JavaHashMap<K, V> {
    /// `new HashMap()`.
    pub fn new() -> Self {
        Self::with_table_size(16)
    }

    /// `new HashMap(initialCapacity)`.
    pub fn with_capacity(initial_capacity: usize) -> Self {
        Self::with_table_size(initial_capacity.next_power_of_two())
    }

    fn with_table_size(initial_capacity: usize) -> Self {
        Self { nodes: Arena(Vec::new()), free: Vec::new(), table: Vec::new(), initial_capacity, len: 0, threshold: 0 }
    }

    fn hash(key: &K) -> i32 {
        let h = key.java_hash();
        h ^ (h as u32 >> 16) as i32
    }

    fn index(&self, hash: i32) -> usize {
        hash as u32 as usize & (self.table.len() - 1)
    }

    fn alloc(&mut self, hash: i32, key: K, value: V, tree: bool) -> usize {
        let node =
            Some(Node { hash, key, value, next: NIL, tree, red: false, parent: NIL, child: [NIL; 2], prev: NIL });
        match self.free.pop() {
            Some(i) => {
                self.nodes.0[i] = node;
                i
            }
            None => {
                self.nodes.0.push(node);
                self.nodes.0.len() - 1
            }
        }
    }

    /// `getNode`.
    fn find(&self, hash: i32, key: &K) -> usize {
        if self.table.is_empty() {
            return NIL;
        }
        let mut p = self.table[self.index(hash)];
        if p == NIL || !self.nodes[p].tree {
            while p != NIL && !(self.nodes[p].hash == hash && self.nodes[p].key == *key) {
                p = self.nodes[p].next;
            }
            return p;
        }
        p = self.nodes.root(p);
        while p != NIL {
            match self.nodes.direction(p, hash, key) {
                Ordering::Less => p = self.nodes[p].child[LEFT],
                Ordering::Greater => p = self.nodes[p].child[RIGHT],
                Ordering::Equal => break,
            }
        }
        p
    }

    /// `put`: returns the previous value.
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        let hash = Self::hash(&key);
        let existing = self.find(hash, &key);
        if existing != NIL {
            return Some(std::mem::replace(&mut self.nodes[existing].value, value));
        }
        if self.table.is_empty() {
            self.resize();
        }
        let i = self.index(hash);
        let first = self.table[i];
        if first == NIL {
            self.table[i] = self.alloc(hash, key, value, false);
        } else if self.nodes[first].tree {
            self.put_tree_val(first, hash, key, value);
        } else {
            let mut tail = first;
            let mut bin_count = 0;
            while self.nodes[tail].next != NIL {
                tail = self.nodes[tail].next;
                bin_count += 1;
            }
            self.nodes[tail].next = self.alloc(hash, key, value, false);
            if bin_count >= TREEIFY_THRESHOLD - 1 {
                self.treeify_bin(hash);
            }
        }
        self.len += 1;
        if self.len > self.threshold {
            self.resize();
        }
        None
    }

    fn resize(&mut self) {
        let width = self.table.len();
        let capacity = if width == 0 { self.initial_capacity } else { 2 * width };
        self.threshold = capacity * 3 / 4;
        let previous = std::mem::replace(&mut self.table, vec![NIL; capacity]);
        for (index, mut node) in previous.into_iter().enumerate() {
            if node == NIL {
                continue;
            }
            if self.nodes[node].next == NIL {
                let destination = self.index(self.nodes[node].hash);
                self.table[destination] = node;
                continue;
            }
            let was_tree = self.nodes[node].tree;
            let mut groups = [(NIL, NIL, 0); 2];
            while node != NIL {
                let destination = self.index(self.nodes[node].hash);
                let (head, tail, len) = &mut groups[(destination - index) / width];
                let following = self.nodes[node].next;
                self.nodes[node].next = NIL;
                if was_tree {
                    self.nodes[node].prev = *tail;
                }
                if *tail == NIL {
                    *head = node;
                } else {
                    self.nodes[*tail].next = node;
                }
                *tail = node;
                *len += 1;
                node = following;
            }
            for (half, (head, _, len)) in groups.into_iter().enumerate() {
                self.table[index + half * width] = head;
                if was_tree && len != 0 {
                    if len <= UNTREEIFY_THRESHOLD {
                        self.nodes.untreeify(head);
                    } else if groups[1 - half].2 != 0 {
                        self.treeify(head);
                    }
                }
            }
        }
    }

    fn treeify_bin(&mut self, hash: i32) {
        if self.table.len() < MIN_TREEIFY_CAPACITY {
            self.resize();
            return;
        }
        let head = self.table[self.index(hash)];
        let (mut e, mut tail) = (head, NIL);
        while e != NIL {
            self.nodes[e].tree = true;
            self.nodes[e].prev = tail;
            tail = e;
            e = self.nodes[e].next;
        }
        self.treeify(head);
    }

    /// `TreeNode.treeify`: builds the tree from the chain starting at `head`.
    fn treeify(&mut self, head: usize) {
        let mut root = NIL;
        let mut x = head;
        while x != NIL {
            let next = self.nodes[x].next;
            self.nodes[x].child = [NIL; 2];
            if root == NIL {
                self.nodes[x].parent = NIL;
                self.nodes[x].red = false;
                root = x;
            } else {
                let mut p = root;
                loop {
                    let side = self.side_for(p, x);
                    let xp = p;
                    p = self.nodes[p].child[side];
                    if p == NIL {
                        self.nodes[x].parent = xp;
                        self.nodes[xp].child[side] = x;
                        root = self.nodes.balance_insertion(root, x);
                        break;
                    }
                }
            }
            x = next;
        }
        self.move_root_to_front(root);
    }

    /// The child slot of `p` under which node `x` is inserted.
    fn side_for(&self, p: usize, x: usize) -> usize {
        match self.nodes.direction(p, self.nodes[x].hash, &self.nodes[x].key) {
            Ordering::Greater => RIGHT,
            _ => LEFT,
        }
    }

    fn move_root_to_front(&mut self, root: usize) {
        if root == NIL {
            return;
        }
        let index = self.index(self.nodes[root].hash);
        let first = self.table[index];
        if root == first {
            return;
        }
        self.table[index] = root;
        let rp = self.nodes[root].prev;
        let rn = self.nodes[root].next;
        if rn != NIL {
            self.nodes[rn].prev = rp;
        }
        if rp != NIL {
            self.nodes[rp].next = rn;
        }
        if first != NIL {
            self.nodes[first].prev = root;
        }
        self.nodes[root].next = first;
        self.nodes[root].prev = NIL;
    }

    /// `TreeNode.putTreeVal` for a key known to be absent.
    fn put_tree_val(&mut self, first: usize, hash: i32, key: K, value: V) {
        let root = self.nodes.root(first);
        let x = self.alloc(hash, key, value, true);
        let mut p = root;
        loop {
            let side = self.side_for(p, x);
            let xp = p;
            p = self.nodes[p].child[side];
            if p == NIL {
                let xpn = self.nodes[xp].next;
                self.nodes[x].next = xpn;
                self.nodes[xp].child[side] = x;
                self.nodes[xp].next = x;
                self.nodes[x].parent = xp;
                self.nodes[x].prev = xp;
                if xpn != NIL {
                    self.nodes[xpn].prev = x;
                }
                let root = self.nodes.balance_insertion(root, x);
                self.move_root_to_front(root);
                return;
            }
        }
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        let e = self.find(Self::hash(key), key);
        (e != NIL).then(|| &self.nodes[e].value)
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.find(Self::hash(key), key) != NIL
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        let hash = Self::hash(key);
        let node = self.find(hash, key);
        if node == NIL {
            return None;
        }
        if self.nodes[node].tree {
            self.remove_tree_node(node);
        } else {
            let index = self.index(hash);
            let next = self.nodes[node].next;
            let mut p = self.table[index];
            if p == node {
                self.table[index] = next;
            } else {
                while self.nodes[p].next != node {
                    p = self.nodes[p].next;
                }
                self.nodes[p].next = next;
            }
        }
        self.len -= 1;
        self.free.push(node);
        self.nodes.0[node].take().map(|n| n.value)
    }

    /// `TreeNode.removeTreeNode` with `movable == true`.
    fn remove_tree_node(&mut self, p: usize) {
        let index = self.index(self.nodes[p].hash);
        let mut first = self.table[index];
        let mut root = first;
        let succ = self.nodes[p].next;
        let pred = self.nodes[p].prev;
        if pred == NIL {
            first = succ;
            self.table[index] = first;
        } else {
            self.nodes[pred].next = succ;
        }
        if succ != NIL {
            self.nodes[succ].prev = pred;
        }
        if first == NIL {
            return;
        }
        root = self.nodes.root(root);
        let a = &mut self.nodes;
        let rl = a[root].child[LEFT];
        if a[root].child[RIGHT] == NIL || rl == NIL || a[rl].child[LEFT] == NIL {
            a.untreeify(first);
            return;
        }

        let root = a.remove_from_tree(root, p);
        self.move_root_to_front(root);
    }

    /// `clear`: the table keeps its size.
    pub fn clear(&mut self) {
        for node in self.nodes.0.iter().flatten() {
            let index = self.index(node.hash);
            self.table[index] = NIL;
        }
        self.nodes.0.clear();
        self.free.clear();
        self.len = 0;
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The order of `keySet()`, `values()`, `entrySet()` and `toString()`.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.table.iter().flat_map(move |&head| {
            std::iter::successors((head != NIL).then_some(head), move |&e| {
                let next = self.nodes[e].next;
                (next != NIL).then_some(next)
            })
            .map(move |e| (&self.nodes[e].key, &self.nodes[e].value))
        })
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(k, _)| k)
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, v)| v)
    }
}

pub(crate) fn fmt_entries<'a, K: fmt::Display + 'a, V: fmt::Display + 'a>(
    f: &mut fmt::Formatter<'_>,
    entries: impl Iterator<Item = (&'a K, &'a V)>,
) -> fmt::Result {
    f.write_str("{")?;
    for (i, (k, v)) in entries.enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{k}={v}")?;
    }
    f.write_str("}")
}

impl<K: JavaHash + fmt::Display, V: fmt::Display> fmt::Display for JavaHashMap<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt_entries(f, self.iter())
    }
}

/// `java.util.HashSet`: a `HashMap` whose keys are the elements.
#[derive(Clone, Debug)]
pub struct JavaHashSet<K>(JavaHashMap<K, ()>);

impl<K: JavaHash> Default for JavaHashSet<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: JavaHash> JavaHashSet<K> {
    /// `new HashSet()`.
    pub fn new() -> Self {
        Self(JavaHashMap::new())
    }

    /// `new HashSet(initialCapacity)`.
    pub fn with_capacity(initial_capacity: usize) -> Self {
        Self(JavaHashMap::with_capacity(initial_capacity))
    }

    /// `add`: true if the element was not present.
    pub fn insert(&mut self, key: K) -> bool {
        self.0.insert(key, ()).is_none()
    }

    pub fn contains(&self, key: &K) -> bool {
        self.0.contains_key(key)
    }

    pub fn remove(&mut self, key: &K) -> bool {
        self.0.remove(key).is_some()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &K> {
        self.0.keys()
    }

    #[doc(hidden)]
    pub fn debug_structure(&self) -> String
    where
        K: fmt::Display,
    {
        let map = &self.0;
        let mut output = format!("T{}", map.table.len());
        let key = |id| {
            if id == NIL { "-".to_string() } else { map.nodes[id].key.to_string() }
        };
        for (bucket, &head) in map.table.iter().enumerate() {
            if head == NIL {
                continue;
            }
            let _ = write!(output, ";{bucket}:");
            let mut id = head;
            while id != NIL {
                let node = &map.nodes[id];
                let _ = write!(output, "{}", node.key);
                if node.tree {
                    let colour = if node.red { 'R' } else { 'B' };
                    let [left, right] = node.child.map(key);
                    let parent = key(node.parent);
                    let previous = key(node.prev);
                    let _ = write!(output, "({colour},{parent},{left},{right},{previous})");
                }
                output.push(' ');
                id = node.next;
            }
        }
        output
    }
}

/// `addAll`, which adds one element at a time without presizing.
impl<K: JavaHash> Extend<K> for JavaHashSet<K> {
    fn extend<I: IntoIterator<Item = K>>(&mut self, iter: I) {
        for key in iter {
            self.insert(key);
        }
    }
}

impl<K: JavaHash + fmt::Display> fmt::Display for JavaHashSet<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[")?;
        for (i, k) in self.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{k}")?;
        }
        f.write_str("]")
    }
}
