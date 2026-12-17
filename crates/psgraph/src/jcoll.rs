//! `java.util.HashSet<Integer>` and `java.util.Hashtable<Integer,Integer>` with JDK 21 iteration
//! order. Private stand-ins until the shared `javacoll` crate is available.

use std::fmt;

const NIL: u32 = u32::MAX;
const TREEIFY_THRESHOLD: usize = 8;
const UNTREEIFY_THRESHOLD: usize = 6;
const MIN_TREEIFY_CAPACITY: usize = 64;

#[derive(Clone, Debug)]
struct Node {
    hash: i32,
    key: i32,
    next: u32,
    prev: u32,
    parent: u32,
    left: u32,
    right: u32,
    red: bool,
    tree: bool,
}

/// A `HashSet<Integer>` created with `new HashSet<>()`. Iteration order equals Java's, including
/// after removals, `clear()` (which keeps the capacity) and tree bins.
#[derive(Clone, Debug, Default)]
pub struct JavaHashSet {
    table: Vec<u32>,
    nodes: Vec<Node>,
    free: Vec<u32>,
    size: usize,
}

impl JavaHashSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.size
    }

    pub fn is_empty(&self) -> bool {
        self.size == 0
    }

    pub fn contains(&self, key: i32) -> bool {
        self.find(key) != NIL
    }

    pub fn iter(&self) -> impl Iterator<Item = i32> + '_ {
        self.table.iter().flat_map(move |&head| {
            std::iter::successors((head != NIL).then_some(head), move |&e| {
                let next = self.nodes[e as usize].next;
                (next != NIL).then_some(next)
            })
            .map(move |e| self.nodes[e as usize].key)
        })
    }

    pub fn to_vec(&self) -> Vec<i32> {
        let mut v = Vec::with_capacity(self.size);
        v.extend(self.iter());
        v
    }

    pub fn clear(&mut self) {
        self.table.fill(NIL);
        self.nodes.clear();
        self.free.clear();
        self.size = 0;
    }

    pub fn add(&mut self, key: i32) -> bool {
        let hash = spread(key);
        if self.table.is_empty() {
            self.resize();
        }
        let i = self.index(hash);
        let mut p = self.table[i];
        if p == NIL {
            let node = self.new_node(hash, key, NIL);
            self.table[i] = node;
        } else {
            if self.nodes[p as usize].key == key {
                return false;
            }
            if self.nodes[p as usize].tree {
                if !self.put_tree_val(p, hash, key) {
                    return false;
                }
            } else {
                let mut bin_count = 0;
                loop {
                    let e = self.nodes[p as usize].next;
                    if e == NIL {
                        let node = self.new_node(hash, key, NIL);
                        self.nodes[p as usize].next = node;
                        if bin_count >= TREEIFY_THRESHOLD - 1 {
                            self.treeify_bin(hash);
                        }
                        break;
                    }
                    if self.nodes[e as usize].key == key {
                        return false;
                    }
                    p = e;
                    bin_count += 1;
                }
            }
        }
        self.size += 1;
        if self.size > self.table.len() / 4 * 3 {
            self.resize();
        }
        true
    }

    pub fn remove(&mut self, key: i32) -> bool {
        let node = self.find(key);
        if node == NIL {
            return false;
        }
        let i = self.index(self.nodes[node as usize].hash);
        if self.nodes[node as usize].tree {
            self.remove_tree_node(node);
        } else if self.table[i] == node {
            self.table[i] = self.nodes[node as usize].next;
        } else {
            let mut p = self.table[i];
            while self.nodes[p as usize].next != node {
                p = self.nodes[p as usize].next;
            }
            self.nodes[p as usize].next = self.nodes[node as usize].next;
        }
        self.free.push(node);
        self.size -= 1;
        true
    }

    /// The table as the vector driver's `structure` prints Java's, for the tests.
    #[doc(hidden)]
    pub fn debug_structure(&self) -> String {
        let mut s = format!("T{}", self.table.len());
        let key = |i: u32| {
            if i == NIL {
                "-".to_string()
            } else {
                self.nodes[i as usize].key.to_string()
            }
        };
        for (i, &head) in self.table.iter().enumerate() {
            if head == NIL {
                continue;
            }
            s += &format!(";{i}:");
            let mut e = head;
            while e != NIL {
                let n = &self.nodes[e as usize];
                s += &n.key.to_string();
                if n.tree {
                    let colour = if n.red { 'R' } else { 'B' };
                    let (parent, left, right, prev) =
                        (key(n.parent), key(n.left), key(n.right), key(n.prev));
                    s += &format!("({colour},{parent},{left},{right},{prev})");
                }
                s.push(' ');
                e = n.next;
            }
        }
        s
    }

    fn index(&self, hash: i32) -> usize {
        hash as u32 as usize & (self.table.len() - 1)
    }

    fn find(&self, key: i32) -> u32 {
        if self.table.is_empty() {
            return NIL;
        }
        let mut e = self.table[self.index(spread(key))];
        while e != NIL && self.nodes[e as usize].key != key {
            e = self.nodes[e as usize].next;
        }
        e
    }

    fn new_node(&mut self, hash: i32, key: i32, next: u32) -> u32 {
        let node = Node {
            hash,
            key,
            next,
            prev: NIL,
            parent: NIL,
            left: NIL,
            right: NIL,
            red: false,
            tree: false,
        };
        match self.free.pop() {
            Some(i) => {
                self.nodes[i as usize] = node;
                i
            }
            None => {
                self.nodes.push(node);
                (self.nodes.len() - 1) as u32
            }
        }
    }

    fn n(&mut self, i: u32) -> &mut Node {
        &mut self.nodes[i as usize]
    }

    fn resize(&mut self) {
        let old_cap = self.table.len();
        if old_cap == 0 {
            self.table = vec![NIL; 16];
            return;
        }
        let old = std::mem::replace(&mut self.table, vec![NIL; old_cap * 2]);
        for (j, &head) in old.iter().enumerate() {
            if head == NIL {
                continue;
            }
            if self.nodes[head as usize].next == NIL {
                let i = self.index(self.nodes[head as usize].hash);
                self.table[i] = head;
                continue;
            }
            let tree = self.nodes[head as usize].tree;
            let (mut lo_head, mut lo_tail, mut hi_head, mut hi_tail) = (NIL, NIL, NIL, NIL);
            let (mut lc, mut hc) = (0, 0);
            let mut e = head;
            while e != NIL {
                let next = self.nodes[e as usize].next;
                self.n(e).next = NIL;
                let (h, t, c) = if self.nodes[e as usize].hash as u32 as usize & old_cap == 0 {
                    (&mut lo_head, &mut lo_tail, &mut lc)
                } else {
                    (&mut hi_head, &mut hi_tail, &mut hc)
                };
                self.nodes[e as usize].prev = *t;
                if *t == NIL {
                    *h = e;
                } else {
                    self.nodes[*t as usize].next = e;
                }
                *t = e;
                *c += 1;
                e = next;
            }
            for (head, count, other, index) in [
                (lo_head, lc, hi_head, j),
                (hi_head, hc, lo_head, j + old_cap),
            ] {
                if head == NIL {
                    continue;
                }
                self.table[index] = head;
                if !tree {
                    continue;
                }
                if count <= UNTREEIFY_THRESHOLD {
                    self.untreeify(head);
                } else if other != NIL {
                    self.treeify(head);
                }
            }
        }
    }

    fn untreeify(&mut self, head: u32) {
        let mut e = head;
        while e != NIL {
            let node = self.n(e);
            node.tree = false;
            node.prev = NIL;
            node.parent = NIL;
            node.left = NIL;
            node.right = NIL;
            node.red = false;
            e = node.next;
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
            let node = self.n(e);
            node.tree = true;
            node.prev = tail;
            tail = e;
            e = node.next;
        }
        self.treeify(head);
    }

    fn treeify(&mut self, head: u32) {
        let mut root = NIL;
        let mut x = head;
        while x != NIL {
            let next = self.nodes[x as usize].next;
            let h = self.nodes[x as usize].hash;
            self.n(x).left = NIL;
            self.n(x).right = NIL;
            if root == NIL {
                self.n(x).parent = NIL;
                self.n(x).red = false;
                root = x;
            } else {
                let mut p = root;
                loop {
                    let left = self.nodes[p as usize].hash >= h;
                    let xp = p;
                    p = if left {
                        self.nodes[p as usize].left
                    } else {
                        self.nodes[p as usize].right
                    };
                    if p == NIL {
                        self.n(x).parent = xp;
                        if left {
                            self.n(xp).left = x;
                        } else {
                            self.n(xp).right = x;
                        }
                        root = self.balance_insertion(root, x);
                        break;
                    }
                }
            }
            x = next;
        }
        self.move_root_to_front(root);
    }

    /// Returns false if the key is already present.
    fn put_tree_val(&mut self, first: u32, h: i32, key: i32) -> bool {
        let root = self.root_of(first);
        let mut p = root;
        loop {
            let ph = self.nodes[p as usize].hash;
            if ph == h {
                return false;
            }
            let left = ph > h;
            let xp = p;
            p = if left {
                self.nodes[p as usize].left
            } else {
                self.nodes[p as usize].right
            };
            if p == NIL {
                let xpn = self.nodes[xp as usize].next;
                let x = self.new_node(h, key, xpn);
                self.n(x).tree = true;
                if left {
                    self.n(xp).left = x;
                } else {
                    self.n(xp).right = x;
                }
                self.n(xp).next = x;
                self.n(x).parent = xp;
                self.n(x).prev = xp;
                if xpn != NIL {
                    self.n(xpn).prev = x;
                }
                let r = self.balance_insertion(root, x);
                self.move_root_to_front(r);
                return true;
            }
        }
    }

    fn root_of(&self, mut r: u32) -> u32 {
        while self.nodes[r as usize].parent != NIL {
            r = self.nodes[r as usize].parent;
        }
        r
    }

    fn move_root_to_front(&mut self, root: u32) {
        if root == NIL {
            return;
        }
        let index = self.index(self.nodes[root as usize].hash);
        let first = self.table[index];
        if root == first {
            return;
        }
        self.table[index] = root;
        let rp = self.nodes[root as usize].prev;
        let rn = self.nodes[root as usize].next;
        if rn != NIL {
            self.n(rn).prev = rp;
        }
        if rp != NIL {
            self.n(rp).next = rn;
        }
        if first != NIL {
            self.n(first).prev = root;
        }
        self.n(root).next = first;
        self.n(root).prev = NIL;
    }

    fn remove_tree_node(&mut self, p: u32) {
        let index = self.index(self.nodes[p as usize].hash);
        let mut first = self.table[index];
        let mut root = first;
        let succ = self.nodes[p as usize].next;
        let pred = self.nodes[p as usize].prev;
        if pred == NIL {
            first = succ;
            self.table[index] = first;
        } else {
            self.n(pred).next = succ;
        }
        if succ != NIL {
            self.n(succ).prev = pred;
        }
        if first == NIL {
            return;
        }
        root = self.root_of(root);
        let rl = self.nodes[root as usize].left;
        if self.nodes[root as usize].right == NIL
            || rl == NIL
            || self.nodes[rl as usize].left == NIL
        {
            self.untreeify(first);
            return;
        }
        let pl = self.nodes[p as usize].left;
        let pr = self.nodes[p as usize].right;
        let replacement = if pl != NIL && pr != NIL {
            let mut s = pr;
            while self.nodes[s as usize].left != NIL {
                s = self.nodes[s as usize].left;
            }
            let c = self.nodes[s as usize].red;
            self.n(s).red = self.nodes[p as usize].red;
            self.n(p).red = c;
            let sr = self.nodes[s as usize].right;
            let pp = self.nodes[p as usize].parent;
            if s == pr {
                self.n(p).parent = s;
                self.n(s).right = p;
            } else {
                let sp = self.nodes[s as usize].parent;
                self.n(p).parent = sp;
                if sp != NIL {
                    if s == self.nodes[sp as usize].left {
                        self.n(sp).left = p;
                    } else {
                        self.n(sp).right = p;
                    }
                }
                self.n(s).right = pr;
                self.n(pr).parent = s;
            }
            self.n(p).left = NIL;
            self.n(p).right = sr;
            if sr != NIL {
                self.n(sr).parent = p;
            }
            self.n(s).left = pl;
            self.n(pl).parent = s;
            self.n(s).parent = pp;
            if pp == NIL {
                root = s;
            } else if p == self.nodes[pp as usize].left {
                self.n(pp).left = s;
            } else {
                self.n(pp).right = s;
            }
            if sr != NIL {
                sr
            } else {
                p
            }
        } else if pl != NIL {
            pl
        } else if pr != NIL {
            pr
        } else {
            p
        };
        if replacement != p {
            let pp = self.nodes[p as usize].parent;
            self.n(replacement).parent = pp;
            if pp == NIL {
                root = replacement;
                self.n(root).red = false;
            } else if p == self.nodes[pp as usize].left {
                self.n(pp).left = replacement;
            } else {
                self.n(pp).right = replacement;
            }
            self.n(p).left = NIL;
            self.n(p).right = NIL;
            self.n(p).parent = NIL;
        }
        let r = if self.nodes[p as usize].red {
            root
        } else {
            self.balance_deletion(root, replacement)
        };
        if replacement == p {
            let pp = self.nodes[p as usize].parent;
            self.n(p).parent = NIL;
            if pp != NIL {
                if p == self.nodes[pp as usize].left {
                    self.n(pp).left = NIL;
                } else if p == self.nodes[pp as usize].right {
                    self.n(pp).right = NIL;
                }
            }
        }
        self.move_root_to_front(r);
    }

    fn red(&self, i: u32) -> bool {
        i != NIL && self.nodes[i as usize].red
    }

    fn rotate_left(&mut self, mut root: u32, p: u32) -> u32 {
        if p == NIL {
            return root;
        }
        let r = self.nodes[p as usize].right;
        if r == NIL {
            return root;
        }
        let rl = self.nodes[r as usize].left;
        self.n(p).right = rl;
        if rl != NIL {
            self.n(rl).parent = p;
        }
        let pp = self.nodes[p as usize].parent;
        self.n(r).parent = pp;
        if pp == NIL {
            root = r;
            self.n(r).red = false;
        } else if self.nodes[pp as usize].left == p {
            self.n(pp).left = r;
        } else {
            self.n(pp).right = r;
        }
        self.n(r).left = p;
        self.n(p).parent = r;
        root
    }

    fn rotate_right(&mut self, mut root: u32, p: u32) -> u32 {
        if p == NIL {
            return root;
        }
        let l = self.nodes[p as usize].left;
        if l == NIL {
            return root;
        }
        let lr = self.nodes[l as usize].right;
        self.n(p).left = lr;
        if lr != NIL {
            self.n(lr).parent = p;
        }
        let pp = self.nodes[p as usize].parent;
        self.n(l).parent = pp;
        if pp == NIL {
            root = l;
            self.n(l).red = false;
        } else if self.nodes[pp as usize].right == p {
            self.n(pp).right = l;
        } else {
            self.n(pp).left = l;
        }
        self.n(l).right = p;
        self.n(p).parent = l;
        root
    }

    fn parent(&self, i: u32) -> u32 {
        if i == NIL {
            NIL
        } else {
            self.nodes[i as usize].parent
        }
    }

    fn balance_insertion(&mut self, mut root: u32, mut x: u32) -> u32 {
        self.n(x).red = true;
        loop {
            let mut xp = self.nodes[x as usize].parent;
            if xp == NIL {
                self.n(x).red = false;
                return x;
            }
            let mut xpp = self.nodes[xp as usize].parent;
            if !self.nodes[xp as usize].red || xpp == NIL {
                return root;
            }
            let xppl = self.nodes[xpp as usize].left;
            if xp == xppl {
                let xppr = self.nodes[xpp as usize].right;
                if self.red(xppr) {
                    self.n(xppr).red = false;
                    self.n(xp).red = false;
                    self.n(xpp).red = true;
                    x = xpp;
                } else {
                    if x == self.nodes[xp as usize].right {
                        x = xp;
                        root = self.rotate_left(root, x);
                        xp = self.nodes[x as usize].parent;
                        xpp = self.parent(xp);
                    }
                    if xp != NIL {
                        self.n(xp).red = false;
                        if xpp != NIL {
                            self.n(xpp).red = true;
                            root = self.rotate_right(root, xpp);
                        }
                    }
                }
            } else if self.red(xppl) {
                self.n(xppl).red = false;
                self.n(xp).red = false;
                self.n(xpp).red = true;
                x = xpp;
            } else {
                if x == self.nodes[xp as usize].left {
                    x = xp;
                    root = self.rotate_right(root, x);
                    xp = self.nodes[x as usize].parent;
                    xpp = self.parent(xp);
                }
                if xp != NIL {
                    self.n(xp).red = false;
                    if xpp != NIL {
                        self.n(xpp).red = true;
                        root = self.rotate_left(root, xpp);
                    }
                }
            }
        }
    }

    fn balance_deletion(&mut self, mut root: u32, mut x: u32) -> u32 {
        loop {
            if x == NIL || x == root {
                return root;
            }
            let mut xp = self.nodes[x as usize].parent;
            if xp == NIL {
                self.n(x).red = false;
                return x;
            }
            if self.nodes[x as usize].red {
                self.n(x).red = false;
                return root;
            }
            let xpl = self.nodes[xp as usize].left;
            if xpl == x {
                let mut xpr = self.nodes[xp as usize].right;
                if self.red(xpr) {
                    self.n(xpr).red = false;
                    self.n(xp).red = true;
                    root = self.rotate_left(root, xp);
                    xp = self.nodes[x as usize].parent;
                    xpr = if xp == NIL {
                        NIL
                    } else {
                        self.nodes[xp as usize].right
                    };
                }
                if xpr == NIL {
                    x = xp;
                    continue;
                }
                let sl = self.nodes[xpr as usize].left;
                let mut sr = self.nodes[xpr as usize].right;
                if !self.red(sr) && !self.red(sl) {
                    self.n(xpr).red = true;
                    x = xp;
                    continue;
                }
                if !self.red(sr) {
                    if sl != NIL {
                        self.n(sl).red = false;
                    }
                    self.n(xpr).red = true;
                    root = self.rotate_right(root, xpr);
                    xp = self.nodes[x as usize].parent;
                    xpr = if xp == NIL {
                        NIL
                    } else {
                        self.nodes[xp as usize].right
                    };
                }
                if xpr != NIL {
                    self.n(xpr).red = self.red(xp);
                    sr = self.nodes[xpr as usize].right;
                    if sr != NIL {
                        self.n(sr).red = false;
                    }
                }
                if xp != NIL {
                    self.n(xp).red = false;
                    root = self.rotate_left(root, xp);
                }
                x = root;
            } else {
                let mut xpl = xpl;
                if self.red(xpl) {
                    self.n(xpl).red = false;
                    self.n(xp).red = true;
                    root = self.rotate_right(root, xp);
                    xp = self.nodes[x as usize].parent;
                    xpl = if xp == NIL {
                        NIL
                    } else {
                        self.nodes[xp as usize].left
                    };
                }
                if xpl == NIL {
                    x = xp;
                    continue;
                }
                let mut sl = self.nodes[xpl as usize].left;
                let sr = self.nodes[xpl as usize].right;
                if !self.red(sl) && !self.red(sr) {
                    self.n(xpl).red = true;
                    x = xp;
                    continue;
                }
                if !self.red(sl) {
                    if sr != NIL {
                        self.n(sr).red = false;
                    }
                    self.n(xpl).red = true;
                    root = self.rotate_left(root, xpl);
                    xp = self.nodes[x as usize].parent;
                    xpl = if xp == NIL {
                        NIL
                    } else {
                        self.nodes[xp as usize].left
                    };
                }
                if xpl != NIL {
                    self.n(xpl).red = self.red(xp);
                    sl = self.nodes[xpl as usize].left;
                    if sl != NIL {
                        self.n(sl).red = false;
                    }
                }
                if xp != NIL {
                    self.n(xp).red = false;
                    root = self.rotate_right(root, xp);
                }
                x = root;
            }
        }
    }
}

fn spread(key: i32) -> i32 {
    key ^ (key as u32 >> 16) as i32
}

/// A `Hashtable<Integer,Integer>` created with `new Hashtable<>()`. Iteration runs from the
/// highest bucket down, newest entry of a bucket first.
#[derive(Clone, Debug)]
pub struct JavaHashtable {
    table: Vec<Vec<(i32, i32)>>,
    count: usize,
}

impl Default for JavaHashtable {
    fn default() -> Self {
        Self {
            table: vec![Vec::new(); 11],
            count: 0,
        }
    }
}

impl JavaHashtable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn index(&self, key: i32) -> usize {
        (key & 0x7FFF_FFFF) as usize % self.table.len()
    }

    pub fn get(&self, key: i32) -> Option<i32> {
        self.table[self.index(key)]
            .iter()
            .find(|e| e.0 == key)
            .map(|e| e.1)
    }

    /// Returns the previous value.
    pub fn put(&mut self, key: i32, value: i32) -> Option<i32> {
        let index = self.index(key);
        if let Some(e) = self.table[index].iter_mut().find(|e| e.0 == key) {
            return Some(std::mem::replace(&mut e.1, value));
        }
        if self.count >= self.table.len() * 3 / 4 {
            self.rehash();
        }
        let index = self.index(key);
        self.table[index].push((key, value));
        self.count += 1;
        None
    }

    // Each bucket is stored oldest first, the reverse of Java's chain, so iteration reverses it.
    fn rehash(&mut self) {
        let new_cap = self.table.len() * 2 + 1;
        let old = std::mem::replace(&mut self.table, vec![Vec::new(); new_cap]);
        for bucket in old.into_iter().rev() {
            for e in bucket.into_iter().rev() {
                self.table[(e.0 & 0x7FFF_FFFF) as usize % new_cap].push(e);
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.table
            .iter()
            .rev()
            .flat_map(|b| b.iter().rev().copied())
    }

    pub fn keys(&self) -> impl Iterator<Item = i32> + '_ {
        self.iter().map(|e| e.0)
    }

    pub fn values(&self) -> impl Iterator<Item = i32> + '_ {
        self.iter().map(|e| e.1)
    }
}

/// `Hashtable.toString()`: `{k=v, k=v}`.
impl fmt::Display for JavaHashtable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("{")?;
        for (n, (k, v)) in self.iter().enumerate() {
            if n > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{k}={v}")?;
        }
        f.write_str("}")
    }
}
