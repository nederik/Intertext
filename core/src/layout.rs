//! Automatic top-down "pyramid" layout (layered / Sugiyama style).
//!
//! 1. Edges that would draw upward (back edges, found by DFS), repeated calls to the same target,
//!    include references and very long edges become *stubs* — drawn by the frontend as a small
//!    `↱ target` jump label instead of a line.
//! 2. Remaining DAG: longest-path layering, dummy nodes for edges spanning several layers.
//! 3. Barycenter sweeps reduce crossings; x positions are relaxed towards neighbours with
//!    order-preserving spacing; each layer's y comes from the tallest node in it.
//! 4. Weakly connected components are laid out separately: the start component on top,
//!    the others in rows below it.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

#[derive(Deserialize, Clone, Debug)]
pub struct LNode {
    pub id: String,
    pub w: f64,
    pub h: f64,
    /// Extra room kept free to the right of the node (e.g. its writer's note); the node itself stays
    /// centred over its links.
    #[serde(default, rename = "extraRight")]
    pub extra_right: f64,
}

#[derive(Deserialize, Clone, Debug)]
pub struct LEdge {
    pub id: String,
    pub from: String,
    pub to: String,
    /// "flow" | "call" | "include"
    #[serde(default)]
    pub kind: String,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct LayoutInput {
    pub nodes: Vec<LNode>,
    pub edges: Vec<LEdge>,
    /// Preferred roots in order (start node first).
    #[serde(default)]
    pub roots: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct RoutedEdge {
    pub id: String,
    /// Intermediate points (dummy node centres), top to bottom.
    pub points: Vec<[f64; 2]>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Stub {
    pub id: String,
    pub from: String,
    pub to: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct LayoutOutput {
    /// Top-left corner of each node.
    pub positions: HashMap<String, [f64; 2]>,
    pub edges: Vec<RoutedEdge>,
    pub stubs: Vec<Stub>,
    pub width: f64,
    pub height: f64,
}

const H_GAP: f64 = 48.0;
const DUMMY_GAP: f64 = 14.0;
const V_GAP: f64 = 90.0;
const COMPONENT_GAP: f64 = 320.0;
const MAX_SPAN: usize = 8;
const DUMMY_W: f64 = 8.0;

struct Graph {
    n: usize,
    w: Vec<f64>,
    extra: Vec<f64>,
    h: Vec<f64>,
    succ: Vec<Vec<(usize, usize)>>, // (target, edge index)
}

pub fn layout(input: &LayoutInput) -> LayoutOutput {
    let index: HashMap<&str, usize> = input.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
    let n = input.nodes.len();
    let mut out = LayoutOutput::default();
    if n == 0 {
        return out;
    }

    // ---- 1. classify edges ----
    let mut cand: Vec<Vec<(usize, usize)>> = vec![vec![]; n];
    let mut stub_edges: Vec<usize> = vec![];
    let mut call_seen = vec![false; n];
    for (ei, e) in input.edges.iter().enumerate() {
        let (Some(&a), Some(&b)) = (index.get(e.from.as_str()), index.get(e.to.as_str())) else { continue };
        if e.kind == "include" || a == b {
            stub_edges.push(ei);
            continue;
        }
        if e.kind == "call" {
            if call_seen[b] {
                stub_edges.push(ei);
                continue;
            }
            call_seen[b] = true;
        }
        cand[a].push((b, ei));
    }

    let mut indeg = vec![0usize; n];
    for s in &cand {
        for &(b, _) in s {
            indeg[b] += 1;
        }
    }
    let mut order_roots: Vec<usize> = input.roots.iter().filter_map(|r| index.get(r.as_str()).copied()).collect();
    order_roots.extend((0..n).filter(|&i| indeg[i] == 0));
    order_roots.extend(0..n);

    // Iterative DFS: back edges become stubs.
    let mut color = vec![0u8; n];
    let mut kept: Vec<Vec<(usize, usize)>> = vec![vec![]; n];
    let mut preorder: Vec<usize> = Vec::with_capacity(n);
    for &r in &order_roots {
        if color[r] != 0 {
            continue;
        }
        let mut stack: Vec<(usize, usize)> = vec![(r, 0)];
        color[r] = 1;
        preorder.push(r);
        while let Some(&mut (v, ref mut i)) = stack.last_mut() {
            if *i < cand[v].len() {
                let (t, ei) = cand[v][*i];
                *i += 1;
                match color[t] {
                    0 => {
                        kept[v].push((t, ei));
                        color[t] = 1;
                        preorder.push(t);
                        stack.push((t, 0));
                    }
                    1 => stub_edges.push(ei),
                    _ => kept[v].push((t, ei)),
                }
            } else {
                color[v] = 2;
                stack.pop();
            }
        }
    }

    // ---- 2. layering (longest path), long edges → stubs, then re-layer ----
    let mut layer = longest_path(n, &kept);
    let mut trimmed: Vec<Vec<(usize, usize)>> = vec![vec![]; n];
    for v in 0..n {
        for &(t, ei) in &kept[v] {
            if layer[t] - layer[v] > MAX_SPAN {
                stub_edges.push(ei);
            } else {
                trimmed[v].push((t, ei));
            }
        }
    }
    layer = longest_path(n, &trimmed);
    let g = Graph {
        n,
        w: input.nodes.iter().map(|x| x.w.max(1.0)).collect(),
        extra: input.nodes.iter().map(|x| x.extra_right.max(0.0)).collect(),
        h: input.nodes.iter().map(|x| x.h.max(1.0)).collect(),
        succ: trimmed,
    };

    // ---- 4. components ----
    let comp = components(&g);
    let comp_count = comp.iter().copied().max().map(|m| m + 1).unwrap_or(0);
    let mut comp_order: Vec<usize> = vec![];
    for &v in &preorder {
        if !comp_order.contains(&comp[v]) {
            comp_order.push(comp[v]);
        }
        if comp_order.len() == comp_count {
            break;
        }
    }

    let mut members: Vec<Vec<usize>> = vec![vec![]; comp_count];
    for &v in &preorder {
        members[comp[v]].push(v);
    }

    let mut pos = vec![[0.0f64; 2]; n];
    let mut edge_points: HashMap<usize, Vec<[f64; 2]>> = HashMap::new();
    let (mut cursor_x, mut row_y, mut row_h) = (0.0f64, 0.0f64, 0.0f64);
    let mut main_w = 0.0f64;
    let mut total_w = 0.0f64;

    for (ci, &c) in comp_order.iter().enumerate() {
        let (w, h, local_pos, local_edges) = layout_component(&g, &members[c], &layer);
        let (ox, oy) = if ci == 0 {
            main_w = w.max(2400.0);
            row_y = h + COMPONENT_GAP;
            (0.0, 0.0)
        } else {
            if cursor_x > 0.0 && cursor_x + w > main_w.max(6000.0) {
                cursor_x = 0.0;
                row_y += row_h + COMPONENT_GAP;
                row_h = 0.0;
            }
            let o = (cursor_x, row_y);
            cursor_x += w + COMPONENT_GAP;
            row_h = row_h.max(h);
            o
        };
        total_w = total_w.max(ox + w);
        for (v, p) in local_pos {
            pos[v] = [p[0] + ox, p[1] + oy];
        }
        for (ei, pts) in local_edges {
            edge_points.insert(ei, pts.into_iter().map(|p| [p[0] + ox, p[1] + oy]).collect());
        }
    }

    for (i, node) in input.nodes.iter().enumerate() {
        out.positions.insert(node.id.clone(), pos[i]);
        out.height = out.height.max(pos[i][1] + g.h[i]);
    }
    out.width = total_w;
    for v in 0..n {
        for &(_, ei) in &g.succ[v] {
            out.edges.push(RoutedEdge { id: input.edges[ei].id.clone(), points: edge_points.remove(&ei).unwrap_or_default() });
        }
    }
    stub_edges.sort_unstable();
    stub_edges.dedup();
    for ei in stub_edges {
        let e = &input.edges[ei];
        out.stubs.push(Stub { id: e.id.clone(), from: e.from.clone(), to: e.to.clone() });
    }
    out
}

fn longest_path(n: usize, succ: &[Vec<(usize, usize)>]) -> Vec<usize> {
    let mut indeg = vec![0usize; n];
    for s in succ {
        for &(t, _) in s {
            indeg[t] += 1;
        }
    }
    let mut layer = vec![0usize; n];
    let mut q: VecDeque<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
    while let Some(v) = q.pop_front() {
        for &(t, _) in &succ[v] {
            layer[t] = layer[t].max(layer[v] + 1);
            indeg[t] -= 1;
            if indeg[t] == 0 {
                q.push_back(t);
            }
        }
    }
    layer
}

fn components(g: &Graph) -> Vec<usize> {
    let mut parent: Vec<usize> = (0..g.n).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    for v in 0..g.n {
        for &(t, _) in &g.succ[v] {
            let (a, b) = (find(&mut parent, v), find(&mut parent, t));
            if a != b {
                parent[a] = b;
            }
        }
    }
    let mut ids: HashMap<usize, usize> = HashMap::new();
    (0..g.n)
        .map(|v| {
            let r = find(&mut parent, v);
            let next = ids.len();
            *ids.entry(r).or_insert(next)
        })
        .collect()
}

type CompResult = (f64, f64, Vec<(usize, [f64; 2])>, Vec<(usize, Vec<[f64; 2]>)>);

/// Lays out one component. Returns (width, height, node positions, edge dummy points).
fn layout_component(g: &Graph, members: &[usize], layer: &[usize]) -> CompResult {
    // Virtual graph: real members + dummies.
    let min_layer = members.iter().map(|&v| layer[v]).min().unwrap_or(0);
    let mut vw: Vec<f64> = vec![];
    let mut vx: Vec<f64> = vec![]; // extra room on the right
    let mut vreal: Vec<Option<usize>> = vec![];
    let mut vlayer: Vec<usize> = vec![];
    let mut local: HashMap<usize, usize> = HashMap::new();
    for &v in members {
        local.insert(v, vw.len());
        vw.push(g.w[v]);
        vx.push(g.extra[v]);
        vreal.push(Some(v));
        vlayer.push(layer[v] - min_layer);
    }
    let mut vsucc: Vec<Vec<usize>> = vec![vec![]; vw.len()];
    let mut chains: Vec<(usize, Vec<usize>)> = vec![]; // (edge index, dummy ids)
    for &v in members {
        for &(t, ei) in &g.succ[v] {
            let (a, b) = (local[&v], local[&t]);
            let span = vlayer[b] - vlayer[a];
            let mut prev = a;
            let mut dummies = vec![];
            for k in 1..span {
                let d = vw.len();
                vw.push(DUMMY_W);
                vx.push(0.0);
                vreal.push(None);
                vlayer.push(vlayer[a] + k);
                vsucc.push(vec![]);
                vsucc[prev].push(d);
                dummies.push(d);
                prev = d;
            }
            vsucc[prev].push(b);
            if !dummies.is_empty() {
                chains.push((ei, dummies));
            }
        }
    }
    let vn = vw.len();
    let mut vpred: Vec<Vec<usize>> = vec![vec![]; vn];
    for a in 0..vn {
        for &b in &vsucc[a] {
            vpred[b].push(a);
        }
    }

    let layers_n = vlayer.iter().copied().max().unwrap_or(0) + 1;
    let mut layers: Vec<Vec<usize>> = vec![vec![]; layers_n];
    // Initial order: members in DFS preorder, dummies after their creation order.
    for v in 0..vn {
        layers[vlayer[v]].push(v);
    }
    let mut rank = vec![0f64; vn];
    let set_ranks = |layers: &Vec<Vec<usize>>, rank: &mut Vec<f64>| {
        for l in layers {
            for (i, &v) in l.iter().enumerate() {
                rank[v] = i as f64;
            }
        }
    };
    set_ranks(&layers, &mut rank);

    // ---- 3. crossing reduction ----
    for _ in 0..6 {
        for li in 1..layers_n {
            sort_by_bary(&mut layers[li], &vpred, &mut rank);
        }
        for li in (0..layers_n.saturating_sub(1)).rev() {
            sort_by_bary(&mut layers[li], &vsucc, &mut rank);
        }
    }

    // ---- x positions ----
    let gap = |a: usize, b: usize| if vreal[a].is_none() || vreal[b].is_none() { DUMMY_GAP } else { H_GAP };
    // Half extents around the node centre: the right side also holds the extra room.
    let left = |v: usize| vw[v] / 2.0;
    let right = |v: usize| vw[v] / 2.0 + vx[v];
    let mut x = vec![0f64; vn]; // centre x
    for l in &layers {
        let mut cur = 0.0;
        for (i, &v) in l.iter().enumerate() {
            if i > 0 {
                cur += gap(l[i - 1], v);
            }
            x[v] = cur + left(v);
            cur += left(v) + right(v);
        }
    }
    let relax = |l: &Vec<usize>, nbrs: &Vec<Vec<usize>>, x: &mut Vec<f64>| {
        if l.is_empty() {
            return;
        }
        let desired: Vec<f64> = l
            .iter()
            .map(|&v| {
                if nbrs[v].is_empty() {
                    x[v]
                } else {
                    nbrs[v].iter().map(|&u| x[u]).sum::<f64>() / nbrs[v].len() as f64
                }
            })
            .collect();
        let k = l.len();
        let mut fwd = desired.clone();
        for i in 1..k {
            let min = fwd[i - 1] + right(l[i - 1]) + gap(l[i - 1], l[i]) + left(l[i]);
            if fwd[i] < min {
                fwd[i] = min;
            }
        }
        let mut bwd = desired;
        for i in (0..k - 1).rev() {
            let max = bwd[i + 1] - left(l[i + 1]) - gap(l[i], l[i + 1]) - right(l[i]);
            if bwd[i] > max {
                bwd[i] = max;
            }
        }
        for i in 0..k {
            x[l[i]] = (fwd[i] + bwd[i]) / 2.0;
        }
    };
    for _ in 0..4 {
        for l in layers.iter().skip(1) {
            relax(l, &vpred, &mut x);
        }
        for l in layers.iter().rev().skip(1) {
            relax(l, &vsucc, &mut x);
        }
    }
    for l in layers.iter().skip(1) {
        relax(l, &vpred, &mut x);
    }

    // ---- y positions ----
    let mut layer_top = vec![0f64; layers_n];
    let mut layer_h = vec![0f64; layers_n];
    for v in 0..vn {
        if let Some(r) = vreal[v] {
            layer_h[vlayer[v]] = layer_h[vlayer[v]].max(g.h[r]);
        }
    }
    let mut y = 0.0;
    for li in 0..layers_n {
        layer_top[li] = y;
        y += layer_h[li].max(20.0) + V_GAP;
    }
    let height = y - V_GAP;

    let min_x = (0..vn).map(|v| x[v] - left(v)).fold(f64::INFINITY, f64::min);
    let max_x = (0..vn).map(|v| x[v] + right(v)).fold(f64::NEG_INFINITY, f64::max);
    let mut positions = vec![];
    for v in 0..vn {
        if let Some(r) = vreal[v] {
            positions.push((r, [x[v] - left(v) - min_x, layer_top[vlayer[v]]]));
        }
    }
    let edges = chains
        .into_iter()
        .map(|(ei, ds)| {
            let pts = ds.iter().map(|&d| [x[d] - min_x, layer_top[vlayer[d]] + layer_h[vlayer[d]] / 2.0]).collect();
            (ei, pts)
        })
        .collect();
    (max_x - min_x, height, positions, edges)
}

fn sort_by_bary(layer: &mut [usize], nbrs: &[Vec<usize>], rank: &mut [f64]) {
    let mut keyed: Vec<(f64, f64, usize)> = layer
        .iter()
        .map(|&v| {
            let key = if nbrs[v].is_empty() {
                rank[v]
            } else {
                nbrs[v].iter().map(|&u| rank[u]).sum::<f64>() / nbrs[v].len() as f64
            };
            (key, rank[v], v)
        })
        .collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    for (i, (_, _, v)) in keyed.into_iter().enumerate() {
        layer[i] = v;
        rank[v] = i as f64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn node(id: &str) -> LNode {
        LNode { id: id.into(), w: 300.0, h: 120.0, extra_right: 0.0 }
    }
    fn edge(id: &str, a: &str, b: &str, kind: &str) -> LEdge {
        LEdge { id: id.into(), from: a.into(), to: b.into(), kind: kind.into() }
    }

    #[test]
    fn back_edges_and_repeat_calls_become_stubs() {
        let input = LayoutInput {
            nodes: vec![node("hub"), node("a"), node("b"), node("call1"), node("call2"), node("tunnel")],
            edges: vec![
                edge("e1", "hub", "a", "flow"),
                edge("e2", "hub", "b", "flow"),
                edge("e3", "a", "hub", "flow"), // back to hub
                edge("e4", "b", "call1", "flow"),
                edge("e5", "b", "call2", "flow"),
                edge("e6", "call1", "tunnel", "call"),
                edge("e7", "call2", "tunnel", "call"), // second caller
            ],
            roots: vec!["hub".into()],
        };
        let out = layout(&input);
        let stubs: Vec<&str> = out.stubs.iter().map(|s| s.id.as_str()).collect();
        assert!(stubs.contains(&"e3"));
        assert!(stubs.contains(&"e7"));
        assert_eq!(out.stubs.len(), 2);
        // Top-down: children are below parents.
        let y = |id: &str| out.positions[id][1];
        assert!(y("a") > y("hub"));
        assert!(y("tunnel") > y("call1"));
        // No overlaps within a layer.
        let (ax, bx) = (out.positions["a"][0], out.positions["b"][0]);
        assert!((ax - bx).abs() >= 300.0);
    }

    #[test]
    fn ten_thousand_nodes_is_fast() {
        let n = 10_000;
        let mut nodes = vec![];
        let mut edges = vec![];
        for i in 0..n {
            nodes.push(LNode { id: format!("n{i}"), w: 300.0, h: 80.0 + (i % 5) as f64 * 20.0, extra_right: 0.0 });
            if i > 0 {
                let parent = (i - 1) / 3;
                edges.push(edge(&format!("t{i}"), &format!("n{parent}"), &format!("n{i}"), "flow"));
            }
            if i > 10 && i % 7 == 0 {
                edges.push(edge(&format!("x{i}"), &format!("n{i}"), &format!("n{}", i / 2), "flow"));
            }
            if i % 11 == 0 && i + 5 < n {
                edges.push(edge(&format!("g{i}"), &format!("n{i}"), &format!("n{}", i + 5), "flow"));
            }
        }
        let input = LayoutInput { nodes, edges, roots: vec!["n0".into()] };
        let t = Instant::now();
        let out = layout(&input);
        let ms = t.elapsed().as_millis();
        assert_eq!(out.positions.len(), n);
        eprintln!("layout of {n} nodes: {ms} ms, {} stubs", out.stubs.len());
        // Debug builds are much slower than release; keep a generous bound here.
        assert!(ms < 20_000, "layout took {ms} ms");
    }

    #[test]
    fn extra_right_room_is_kept_free() {
        let mut noted = node("a");
        noted.extra_right = 220.0;
        let input = LayoutInput {
            nodes: vec![node("root"), noted, node("b")],
            edges: vec![edge("e1", "root", "a", "flow"), edge("e2", "root", "b", "flow")],
            roots: vec!["root".into()],
        };
        let out = layout(&input);
        let (a, b) = (out.positions["a"][0], out.positions["b"][0]);
        let (l, r) = if a < b { (a, b) } else { (b, a) };
        let l_extent = if a < b { 300.0 + 220.0 } else { 300.0 };
        assert!(r - l >= l_extent, "siblings overlap the reserved room: {l} {r}");
    }
}
