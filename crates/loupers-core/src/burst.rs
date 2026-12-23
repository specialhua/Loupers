use std::collections::BTreeMap;
#[derive(Default)]
struct Node {
    hash: u64,
    ids: Vec<usize>,
    next: BTreeMap<u32, usize>,
}
#[derive(Default)]
pub struct BkTree(Vec<Node>);
impl BkTree {
    pub fn add(&mut self, hash: u64, id: usize) {
        let mut i = 0;
        while i < self.0.len() {
            let d = (hash ^ self.0[i].hash).count_ones();
            if d == 0 {
                self.0[i].ids.push(id);
                return;
            }
            let n = self.0.len();
            i = *self.0[i].next.entry(d).or_insert(n)
        }
        self.0.push(Node {
            hash,
            ids: vec![id],
            ..Default::default()
        })
    }
    pub fn near(&self, hash: u64, r: u32) -> Vec<usize> {
        let mut hits = vec![];
        let mut stack = vec![0];
        while let Some(i) = stack.pop() {
            let Some(n) = self.0.get(i) else { break };
            let d = (hash ^ n.hash).count_ones();
            if d <= r {
                // Preserve a stable anchor even in a long burst of identical hashes.
                hits.push((d, 0, n.ids[0]));
                hits.extend(
                    n.ids[1..]
                        .iter()
                        .rev()
                        .take(31)
                        .map(|&j| (d, usize::MAX - j, j)),
                );
                if hits.len() > 128 {
                    hits.sort_unstable();
                    hits.truncate(32)
                }
            }
            stack.extend(n.next.range(d.saturating_sub(r)..=d + r).map(|(_, j)| *j));
        }
        hits.sort_unstable();
        hits.into_iter().take(32).map(|x| x.2).collect()
    }
}
#[derive(Default)]
pub struct Graph {
    adj: Vec<Vec<(usize, f32)>>,
    pub errors: usize,
}
impl Graph {
    pub fn new(n: usize) -> Self {
        Self {
            adj: vec![vec![]; n],
            errors: 0,
        }
    }
    pub fn link(&mut self, a: usize, b: usize, score: f32) {
        if (0.5..=1.).contains(&score) && a != b {
            self.adj[a].push((b, score));
            self.adj[b].push((a, score))
        }
    }
    pub fn edges(&self) -> usize {
        self.adj.iter().map(Vec::len).sum::<usize>() / 2
    }
    pub fn groups(&self, pct: u8) -> Vec<Vec<usize>> {
        let limit = pct as f32 / 100.;
        let mut degree: Vec<_> = self
            .adj
            .iter()
            .map(|row| row.iter().filter(|e| e.1 >= limit).count())
            .collect();
        let mut seeds: std::collections::BinaryHeap<_> = degree
            .iter()
            .enumerate()
            .map(|(i, &d)| (d, std::cmp::Reverse(i)))
            .collect();
        let mut used = vec![false; degree.len()];
        let mut groups = vec![];
        while let Some((n, std::cmp::Reverse(i))) = seeds.pop() {
            if n == 0 {
                break;
            }
            if used[i] || degree[i] != n {
                continue;
            }
            let mut g = vec![i];
            used[i] = true;
            for &(j, s) in &self.adj[i] {
                if !used[j] && s >= limit {
                    used[j] = true;
                    g.push(j)
                }
            }
            for &j in &g {
                for &(k, s) in &self.adj[j] {
                    if !used[k] && s >= limit {
                        degree[k] -= 1;
                        seeds.push((degree[k], std::cmp::Reverse(k)))
                    }
                }
            }
            groups.push(g)
        }
        groups.sort_by_key(|g| g[0]);
        groups
    }
}
#[test]
fn hamming_radius() {
    let mut t = BkTree::default();
    for i in 0..128 {
        t.add(i, i as usize)
    }
    for h in 0..128 {
        let mut got = t.near(h, 2);
        got.sort();
        assert_eq!(
            got,
            (0..128)
                .filter(|x| (h ^ x).count_ones() <= 2)
                .map(|x| x as usize)
                .collect::<Vec<_>>()
        )
    }
}
#[test]
fn representative_bound() {
    let mut g = Graph::new(6);
    for i in 0..5 {
        g.link(i, i + 1, 0.8)
    }
    g.link(0, 5, 0.49);
    assert_eq!(g.edges(), 5);
    assert_eq!(g.groups(75), [vec![1, 0, 2], vec![4, 3, 5]]);
    assert!(g.groups(90).is_empty())
}
