//! 分頁裡的自由分割（B7）：一棵樹，葉子是終端（會話 ID），節點是一組左右（`Row`）或上下（`Column`）
//! 排列的子節點，各有權重（佔的比例）。
//!
//! 規則：
//! - 同方向的分割攤平成一層（左右分了再左右分，是同一列的三格，不是兩層）；
//! - 只剩一個子節點的分割收起來（關掉一個終端，旁邊的接手它的空間）；
//! - 這裡只有資料與計算，不碰 GPUI，方便測試。

// 佈局存在 plumed（只有 unix 有），JSON 只在那裡用。
#[cfg(unix)]
use serde_json::{Value, json};

/// 排列方向：`Row` 左右（⌘D），`Column` 上下（⌘⇧D）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Row,
    Column,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Leaf(u64),
    Split {
        axis: Axis,
        /// (權重, 子節點)；權重只看相對大小。
        children: Vec<(f32, Node)>,
    },
}

/// 版面上的一塊（任意單位）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// 自動放新終端時假設的舞台寬高比（約略就好：只用來決定沿哪一邊分）。
pub const STAGE_ASPECT: f32 = 1.6;

impl Node {
    /// 照畫面的閱讀順序：由上而下、同一高度由左而右（⌘]、⌘[ 與分頁裡的順序用它）。
    pub fn reading_order(&self) -> Vec<u64> {
        let mut rs = Vec::new();
        self.rects(
            Rect {
                x: 0.0,
                y: 0.0,
                w: STAGE_ASPECT,
                h: 1.0,
            },
            &mut rs,
        );
        // 浮點誤差：同一列的上緣可能差一點點。
        let key = |r: &Rect| ((r.y * 1000.0).round() as i64, (r.x * 1000.0).round() as i64);
        rs.sort_by_key(|(_, r)| key(r));
        rs.into_iter().map(|(s, _)| s).collect()
    }

    pub fn contains(&self, s: u64) -> bool {
        match self {
            Node::Leaf(x) => *x == s,
            Node::Split { children, .. } => children.iter().any(|(_, c)| c.contains(s)),
        }
    }

    /// `old` 的位置換成 `new`。`old` 不在樹裡就回傳 false。
    pub fn replace(&mut self, old: u64, new: u64) -> bool {
        match self {
            Node::Leaf(s) if *s == old => {
                *s = new;
                true
            }
            Node::Leaf(_) => false,
            Node::Split { children, .. } => children.iter_mut().any(|(_, c)| c.replace(old, new)),
        }
    }

    /// 把 `target` 分成兩半，`new` 放在後面（右邊或下面）。`target` 不在樹裡就回傳 false。
    pub fn split(&mut self, target: u64, new: u64, axis: Axis) -> bool {
        match self {
            Node::Leaf(s) if *s == target => {
                *self = Node::Split {
                    axis,
                    children: vec![(1.0, Node::Leaf(target)), (1.0, Node::Leaf(new))],
                };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { axis: a, children } => {
                // 同方向：在同一層插在它後面，兩個平分它原來的空間（其他格不動）。
                if *a == axis
                    && let Some(i) = children.iter().position(|(_, n)| *n == Node::Leaf(target))
                {
                    let half = children[i].0 / 2.0;
                    children[i].0 = half;
                    children.insert(i + 1, (half, Node::Leaf(new)));
                    return true;
                }
                children.iter_mut().any(|(_, c)| c.split(target, new, axis))
            }
        }
    }

    /// 拿掉一個終端；它的空間給前一格（第一格時給後一格）。
    fn remove_inner(&mut self, s: u64) -> bool {
        let Node::Split { children, .. } = self else {
            return false;
        };
        if let Some(i) = children.iter().position(|(_, n)| *n == Node::Leaf(s)) {
            let (w, _) = children.remove(i);
            if let Some(c) = children.get_mut(i.saturating_sub(1)) {
                c.0 += w;
            }
            return true;
        }
        children.iter_mut().any(|(_, c)| c.remove_inner(s))
    }

    /// 收起只剩一個子節點的分割，攤平同方向的巢狀分割（權重按比例換算）。
    pub fn normalize(self) -> Node {
        let Node::Split { axis, children } = self else {
            return self;
        };
        let mut out: Vec<(f32, Node)> = Vec::new();
        for (w, c) in children {
            match c.normalize() {
                Node::Split {
                    axis: inner,
                    children: cc,
                } if inner == axis => {
                    let total: f32 = cc.iter().map(|(x, _)| x).sum();
                    for (x, n) in cc {
                        out.push((w * x / total.max(f32::EPSILON), n));
                    }
                }
                other => out.push((w, other)),
            }
        }
        if out.len() == 1 {
            out.pop().map(|(_, n)| n).expect("one child")
        } else {
            Node::Split {
                axis,
                children: out,
            }
        }
    }

    /// 每個終端在版面上的位置（`r` 是整塊的大小；不算分隔條）。
    pub fn rects(&self, r: Rect, out: &mut Vec<(u64, Rect)>) {
        match self {
            Node::Leaf(s) => out.push((*s, r)),
            Node::Split { axis, children } => {
                let total: f32 = children.iter().map(|(w, _)| w).sum();
                let mut at = 0.0;
                for (w, c) in children {
                    let f = w / total.max(f32::EPSILON);
                    let sub = match axis {
                        Axis::Row => Rect {
                            x: r.x + at * r.w,
                            y: r.y,
                            w: f * r.w,
                            h: r.h,
                        },
                        Axis::Column => Rect {
                            x: r.x,
                            y: r.y + at * r.h,
                            w: r.w,
                            h: f * r.h,
                        },
                    };
                    at += f;
                    c.rects(sub, out);
                }
            }
        }
    }

    /// 照路徑（每層第幾個子節點）找節點。
    pub fn at_mut(&mut self, path: &[usize]) -> Option<&mut Node> {
        match path.split_first() {
            None => Some(self),
            Some((&i, rest)) => match self {
                Node::Split { children, .. } => children.get_mut(i)?.1.at_mut(rest),
                Node::Leaf(_) => None,
            },
        }
    }

    /// 形狀相同（不看權重）。
    #[cfg(test)]
    pub fn same_shape(&self, other: &Node) -> bool {
        match (self, other) {
            (Node::Leaf(a), Node::Leaf(b)) => a == b,
            (
                Node::Split {
                    axis: a,
                    children: x,
                },
                Node::Split {
                    axis: b,
                    children: y,
                },
            ) => {
                a == b
                    && x.len() == y.len()
                    && x.iter().zip(y).all(|((_, p), (_, q))| p.same_shape(q))
            }
            _ => false,
        }
    }

    /// 存進 plumed 的佈局 JSON（只有 unix 有 plumed）。
    #[cfg(unix)]
    pub fn to_json(&self) -> Value {
        match self {
            Node::Leaf(s) => json!({ "leaf": s }),
            Node::Split { axis, children } => json!({
                "axis": match axis { Axis::Row => "row", Axis::Column => "column" },
                "children": children
                    .iter()
                    .map(|(w, c)| json!({ "w": w, "node": c.to_json() }))
                    .collect::<Vec<_>>(),
            }),
        }
    }

    /// 讀回 [`Node::to_json`] 存的樹；看不懂的部分略過（整棵都看不懂就是 None）。
    #[cfg(unix)]
    pub fn from_json(v: &Value) -> Option<Node> {
        if let Some(s) = v["leaf"].as_u64() {
            return Some(Node::Leaf(s));
        }
        let axis = match v["axis"].as_str()? {
            "row" => Axis::Row,
            "column" => Axis::Column,
            _ => return None,
        };
        let children: Vec<(f32, Node)> = v["children"]
            .as_array()?
            .iter()
            .filter_map(|c| {
                let w = c["w"].as_f64().map(|w| w as f32).unwrap_or(1.0);
                let w = if w.is_finite() && w > 0.0 { w } else { 1.0 };
                Some((w, Node::from_json(&c["node"])?))
            })
            .collect();
        match children.len() {
            0 => None,
            _ => Some(Node::Split { axis, children }.normalize()),
        }
    }
}

/// 從樹裡拿掉一個終端；樹空了就是 None。
pub fn remove(root: &mut Option<Node>, s: u64) -> bool {
    match root {
        None => false,
        Some(Node::Leaf(x)) if *x == s => {
            *root = None;
            true
        }
        Some(n) => {
            let removed = n.remove_inner(s);
            if removed {
                *n = n.clone().normalize();
            }
            removed
        }
    }
}

/// 自動放一個新終端：挑最大的一格（一樣大時挑 `prefer`，通常是焦點），沿長邊分成兩半。
/// 一個個加進來會排成：一格 → 左右 → 左邊大、右邊上下 → 兩列兩欄……
pub fn auto_insert(root: &mut Option<Node>, new: u64, prefer: Option<u64>) {
    let Some(n) = root else {
        *root = Some(Node::Leaf(new));
        return;
    };
    let mut rs = Vec::new();
    n.rects(
        Rect {
            x: 0.0,
            y: 0.0,
            w: STAGE_ASPECT,
            h: 1.0,
        },
        &mut rs,
    );
    let area = |r: &Rect| r.w * r.h;
    let best = rs.iter().map(|(_, r)| area(r)).fold(0.0, f32::max);
    let big = |r: &Rect| area(r) >= best * 0.99;
    let Some(&(target, r)) = rs
        .iter()
        .find(|(s, r)| Some(*s) == prefer && big(r))
        .or_else(|| rs.iter().find(|(_, r)| big(r)))
    else {
        return;
    };
    let axis = if r.w >= r.h { Axis::Row } else { Axis::Column };
    n.split(target, new, axis);
}

/// 往某個方向（`dx`、`dy` 是 -1、0、1）最近的終端：在那一邊、和自己有重疊的格子裡挑最近的。
pub fn neighbor(root: &Node, from: u64, dx: i32, dy: i32) -> Option<u64> {
    let mut rs = Vec::new();
    root.rects(
        Rect {
            x: 0.0,
            y: 0.0,
            w: STAGE_ASPECT,
            h: 1.0,
        },
        &mut rs,
    );
    let &(_, me) = rs.iter().find(|(s, _)| *s == from)?;
    const EPS: f32 = 1e-4;
    let overlap = |a0: f32, a1: f32, b0: f32, b1: f32| (a1.min(b1) - a0.max(b0)).max(0.0);
    rs.iter()
        .filter(|(s, _)| *s != from)
        .filter_map(|&(s, r)| {
            let (gap, shared) = match (dx, dy) {
                (1, _) => (
                    r.x - (me.x + me.w),
                    overlap(me.y, me.y + me.h, r.y, r.y + r.h),
                ),
                (-1, _) => (
                    me.x - (r.x + r.w),
                    overlap(me.y, me.y + me.h, r.y, r.y + r.h),
                ),
                (_, 1) => (
                    r.y - (me.y + me.h),
                    overlap(me.x, me.x + me.w, r.x, r.x + r.w),
                ),
                (_, -1) => (
                    me.y - (r.y + r.h),
                    overlap(me.x, me.x + me.w, r.x, r.x + r.w),
                ),
                _ => return None,
            };
            (gap > -EPS && shared > EPS).then_some((s, gap, shared))
        })
        // 最近的；一樣近時挑重疊最多的。
        .min_by(|a, b| {
            a.1.partial_cmp(&b.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal))
        })
        .map(|(s, _, _)| s)
}

/// 排成一列（左右並排，一樣寬）。
pub fn row(sessions: &[u64]) -> Option<Node> {
    line(Axis::Row, sessions)
}

fn line(axis: Axis, sessions: &[u64]) -> Option<Node> {
    match sessions {
        [] => None,
        [s] => Some(Node::Leaf(*s)),
        _ => Some(Node::Split {
            axis,
            children: sessions.iter().map(|s| (1.0, Node::Leaf(*s))).collect(),
        }),
    }
}

/// 排成網格：每列 ⌈√n⌉ 個，一列列往下（最後一列不滿時，那幾格比較寬）。
pub fn grid(sessions: &[u64]) -> Option<Node> {
    let n = sessions.len();
    if n <= 2 {
        return row(sessions);
    }
    let cols = (n as f64).sqrt().ceil() as usize;
    let rows: Vec<(f32, Node)> = sessions
        .chunks(cols)
        .filter_map(row)
        .map(|r| (1.0, r))
        .collect();
    Some(
        Node::Split {
            axis: Axis::Column,
            children: rows,
        }
        .normalize(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(s: u64) -> Node {
        Node::Leaf(s)
    }

    fn split(axis: Axis, children: Vec<Node>) -> Node {
        Node::Split {
            axis,
            children: children.into_iter().map(|c| (1.0, c)).collect(),
        }
    }

    /// 分割：不同方向長出一層，同方向攤平在同一層、平分原來那一格。
    #[test]
    fn splitting_nests_across_and_flattens_along() {
        let mut t = leaf(1);
        assert!(t.split(1, 2, Axis::Row));
        assert_eq!(t, split(Axis::Row, vec![leaf(1), leaf(2)]));
        // 同方向：同一層，2 的空間被平分，1 不動。
        assert!(t.split(2, 3, Axis::Row));
        let Node::Split { children, .. } = &t else {
            panic!()
        };
        let w: Vec<f32> = children.iter().map(|(w, _)| *w).collect();
        assert_eq!(w, vec![1.0, 0.5, 0.5]);
        assert_eq!(t.reading_order(), vec![1, 2, 3]);
        // 不同方向：3 變成上下兩格。
        assert!(t.split(3, 4, Axis::Column));
        assert!(t.same_shape(&split(
            Axis::Row,
            vec![
                leaf(1),
                leaf(2),
                split(Axis::Column, vec![leaf(3), leaf(4)])
            ]
        )));
        assert!(!t.split(9, 5, Axis::Row));
        // 換掉一個：位置與形狀不變。
        assert!(t.replace(4, 8));
        assert_eq!(t.reading_order(), vec![1, 2, 3, 8]);
        assert!(!t.replace(4, 9));
    }

    /// 關掉：空間給旁邊的格子；只剩一格的分割收起來；同方向的攤平。
    #[test]
    fn removing_gives_space_to_the_neighbour_and_collapses() {
        let mut t = Some(split(
            Axis::Row,
            vec![leaf(1), split(Axis::Column, vec![leaf(2), leaf(3)])],
        ));
        assert!(remove(&mut t, 3));
        assert_eq!(t, Some(split(Axis::Row, vec![leaf(1), leaf(2)])));
        assert!(remove(&mut t, 1));
        assert_eq!(t, Some(leaf(2)));
        assert!(remove(&mut t, 2));
        assert_eq!(t, None);
        assert!(!remove(&mut t, 2));

        // 中間那層拿掉後，同方向的子節點併上來，比例照算。
        let mut t = Some(Node::Split {
            axis: Axis::Row,
            children: vec![
                (1.0, leaf(1)),
                (
                    1.0,
                    Node::Split {
                        axis: Axis::Column,
                        children: vec![
                            (1.0, leaf(2)),
                            (
                                1.0,
                                Node::Split {
                                    axis: Axis::Row,
                                    children: vec![(1.0, leaf(3)), (3.0, leaf(4))],
                                },
                            ),
                        ],
                    },
                ),
            ],
        });
        assert!(remove(&mut t, 2));
        assert_eq!(
            t,
            Some(Node::Split {
                axis: Axis::Row,
                children: vec![(1.0, leaf(1)), (0.25, leaf(3)), (0.75, leaf(4))],
            })
        );
    }

    /// 自動放：一格 → 左右 → 左邊大、右邊上下 → 兩列兩欄。
    #[test]
    fn auto_insert_tiles_by_the_longer_side() {
        let mut t = None;
        auto_insert(&mut t, 1, None);
        assert_eq!(t, Some(leaf(1)));
        auto_insert(&mut t, 2, Some(1));
        assert_eq!(t, Some(split(Axis::Row, vec![leaf(1), leaf(2)])));
        // 兩格一樣大：分焦點的那一格（2），它比較高，所以上下分。
        auto_insert(&mut t, 3, Some(2));
        assert!(t.as_ref().unwrap().same_shape(&split(
            Axis::Row,
            vec![leaf(1), split(Axis::Column, vec![leaf(2), leaf(3)])]
        )));
        // 1 最大：上下分它。
        auto_insert(&mut t, 4, Some(3));
        assert!(t.as_ref().unwrap().same_shape(&split(
            Axis::Row,
            vec![
                split(Axis::Column, vec![leaf(1), leaf(4)]),
                split(Axis::Column, vec![leaf(2), leaf(3)])
            ]
        )));
    }

    /// 閱讀順序：一列一列，不是一欄一欄。
    #[test]
    fn reading_order_goes_row_by_row() {
        let t = split(
            Axis::Row,
            vec![
                split(Axis::Column, vec![leaf(1), leaf(3)]),
                split(Axis::Column, vec![leaf(2), leaf(4)]),
            ],
        );
        assert_eq!(t.reading_order(), vec![1, 2, 3, 4]);
    }

    /// 方向鍵：往那一邊、有重疊、最近的那一格。
    #[test]
    fn neighbours_follow_the_picture() {
        // ┌───┬───┐
        // │ 1 │ 2 │
        // │   ├───┤
        // │   │ 3 │
        // └───┴───┘
        let t = split(
            Axis::Row,
            vec![leaf(1), split(Axis::Column, vec![leaf(2), leaf(3)])],
        );
        assert_eq!(neighbor(&t, 1, 1, 0), Some(2));
        assert_eq!(neighbor(&t, 3, -1, 0), Some(1));
        assert_eq!(neighbor(&t, 2, 0, 1), Some(3));
        assert_eq!(neighbor(&t, 3, 0, -1), Some(2));
        assert_eq!(neighbor(&t, 1, -1, 0), None);
        assert_eq!(neighbor(&t, 2, 1, 0), None);
        assert_eq!(neighbor(&t, 9, 1, 0), None);
    }

    /// 並排與網格。
    #[test]
    fn rows_and_grids() {
        assert_eq!(row(&[]), None);
        assert_eq!(row(&[1]), Some(leaf(1)));
        assert_eq!(grid(&[1, 2]), row(&[1, 2]));
        assert_eq!(
            grid(&[1, 2, 3, 4, 5]),
            Some(split(
                Axis::Column,
                vec![
                    split(Axis::Row, vec![leaf(1), leaf(2), leaf(3)]),
                    split(Axis::Row, vec![leaf(4), leaf(5)]),
                ]
            ))
        );
        // 3 個：上面兩個、下面一個（一整列寬）。
        assert_eq!(
            grid(&[1, 2, 3]),
            Some(split(
                Axis::Column,
                vec![split(Axis::Row, vec![leaf(1), leaf(2)]), leaf(3)]
            ))
        );
    }

    /// 存進 JSON 再讀回來一樣；看不懂的節點略過。
    #[cfg(unix)]
    #[test]
    fn json_round_trip() {
        let t = Node::Split {
            axis: Axis::Row,
            children: vec![
                (2.0, leaf(1)),
                (1.0, split(Axis::Column, vec![leaf(2), leaf(3)])),
            ],
        };
        assert_eq!(Node::from_json(&t.to_json()), Some(t));
        let v = json!({ "axis": "row", "children": [
            { "w": 1.0, "node": { "leaf": 1 } },
            { "w": -3.0, "node": { "leaf": 2 } },
            { "w": 1.0, "node": { "what": 3 } },
        ]});
        assert_eq!(
            Node::from_json(&v),
            Some(split(Axis::Row, vec![leaf(1), leaf(2)]))
        );
        assert_eq!(Node::from_json(&json!({ "axis": "diagonal" })), None);
        let v = json!({ "axis": "row", "children": [{ "w": 1.0, "node": { "leaf": 7 } }] });
        assert_eq!(Node::from_json(&v), Some(leaf(7)));
    }
}
