//! The Ward merge tree, truncated to its top merges when there are many
//! fighters.

use std::path::Path;

use plotters::prelude::*;
use plotters::style::text_anchor::{HPos, Pos, VPos};

use super::{Drawn, FONT, PALETTE};
use crate::analysis::ward::Dendrogram;

const SIZE: (u32, u32) = (1100, 640);
/// Approximate width of one label character at the label font size.
const LABEL_CHAR_WIDTH: i32 = 7;
/// Show every fighter up to this many; beyond it, show the top merges only.
const MAX_NAMED_LEAVES: usize = 40;
/// How many leaves a truncated tree shows.
const TRUNCATED_LEAVES: usize = 30;
/// Horizontal distance between neighbouring leaves, in chart units.
const LEAF_SPACING: f64 = 10.0;

pub(super) fn draw(path: &Path, tree: &Dendrogram, names: &[String]) -> Drawn {
    let root = SVGBackend::new(path, SIZE).into_drawing_area();
    root.fill(&WHITE)?;
    let layout = Layout::of(tree, names);
    let top = tree
        .merges()
        .last()
        .map_or(1.0, |m| m.height)
        .max(f64::EPSILON)
        * 1.05;
    let width = layout.leaves.len().max(1) as f64 * LEAF_SPACING;

    let truncated = tree.leaves() > MAX_NAMED_LEAVES;
    // Room for the rotated leaf labels, sized to the longest one.
    let label_room = layout
        .leaves
        .iter()
        .map(|leaf| leaf.label().chars().count() as i32)
        .max()
        .unwrap_or(0)
        * LABEL_CHAR_WIDTH
        + 12;
    let mut chart = ChartBuilder::on(&root)
        .caption(
            "Hierarchical clustering dendrogram (Ward linkage)",
            (FONT, 22),
        )
        .margin(16)
        .margin_bottom((label_room + 40) as u32)
        .y_label_area_size(64)
        .build_cartesian_2d(0.0..width, 0.0..top)?;
    chart
        .configure_mesh()
        .disable_x_mesh()
        .disable_x_axis()
        .y_desc("Ward distance")
        .y_label_formatter(&|v| format!("{v:.0}"))
        .light_line_style(WHITE.mix(0.0))
        .draw()?;
    chart.draw_series(
        layout
            .links
            .iter()
            .map(|link| PathElement::new(link.to_vec(), PALETTE[0].stroke_width(1))),
    )?;

    let label_style = TextStyle::from((FONT, 12).into_font())
        .transform(FontTransform::Rotate90)
        .pos(Pos::new(HPos::Left, VPos::Center));
    for leaf in &layout.leaves {
        let (px, py) = chart.backend_coord(&(leaf.x, 0.0));
        root.draw(&Text::new(leaf.label(), (px, py + 6), &label_style))?;
    }
    let caption = if truncated {
        format!("top {TRUNCATED_LEAVES} clusters; (n) = fighters merged into a leaf")
    } else {
        "fighter".to_owned()
    };
    let (_, bottom) = chart.backend_coord(&(0.0, 0.0));
    root.draw(&Text::new(
        caption,
        (SIZE.0 as i32 / 2, bottom + label_room + 8),
        TextStyle::from((FONT, 14).into_font()).pos(Pos::new(HPos::Center, VPos::Top)),
    ))?;
    root.present()?;
    Ok(())
}

/// A shown leaf: one named fighter, or a whole cluster below the truncation.
struct Leaf {
    x: f64,
    name: Option<String>,
    fighters: usize,
}

impl Leaf {
    /// The fighter's name, or `(n)` for a truncated cluster of `n` fighters.
    fn label(&self) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| format!("({})", self.fighters))
    }
}

/// The shown leaves, left to right, and the U-shaped link for every shown
/// merge (left top, left bottom joined over the merge height).
struct Layout {
    leaves: Vec<Leaf>,
    links: Vec<[(f64, f64); 4]>,
}

impl Layout {
    fn of(tree: &Dendrogram, names: &[String]) -> Self {
        let n = tree.leaves();
        let shown_merges = if n > MAX_NAMED_LEAVES {
            TRUNCATED_LEAVES - 1
        } else {
            n.saturating_sub(1)
        };
        let mut layout = Self {
            leaves: Vec::new(),
            links: Vec::new(),
        };
        if n >= 2 {
            let first_shown = tree.merges().len() - shown_merges;
            layout.place(tree, names, 2 * n - 2, first_shown);
        } else if let Some(name) = names.first() {
            layout.leaves.push(Leaf {
                x: LEAF_SPACING / 2.0,
                name: Some(name.clone()),
                fighters: 1,
            });
        }
        layout
    }

    /// Lays out the subtree under cluster `id`, returning its (x, height).
    fn place(
        &mut self,
        tree: &Dendrogram,
        names: &[String],
        id: usize,
        first_shown: usize,
    ) -> (f64, f64) {
        let n = tree.leaves();
        let merge_index = id.checked_sub(n);
        match merge_index {
            Some(m) if m >= first_shown => {
                let merge = tree.merges()[m];
                let left = self.place(tree, names, merge.left, first_shown);
                let right = self.place(tree, names, merge.right, first_shown);
                self.links.push([
                    (left.0, left.1),
                    (left.0, merge.height),
                    (right.0, merge.height),
                    (right.0, right.1),
                ]);
                ((left.0 + right.0) / 2.0, merge.height)
            }
            _ => {
                let x = (self.leaves.len() as f64 + 0.5) * LEAF_SPACING;
                let (name, fighters) = match merge_index {
                    None => (
                        Some(names.get(id).cloned().unwrap_or_else(|| id.to_string())),
                        1,
                    ),
                    Some(m) => (None, tree.merges()[m].size),
                };
                self.leaves.push(Leaf { x, name, fighters });
                (x, 0.0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_trees_name_every_fighter() {
        let points = vec![vec![0.0], vec![1.0], vec![5.0]];
        let names: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        let layout = Layout::of(&Dendrogram::ward(&points), &names);
        let labels: Vec<String> = layout.leaves.iter().map(Leaf::label).collect();
        assert_eq!(labels.len(), 3);
        assert!(labels.contains(&"a".to_owned()) && labels.contains(&"c".to_owned()));
        assert_eq!(layout.links.len(), 2);
    }

    #[test]
    fn large_trees_truncate_to_the_top_merges() {
        let points: Vec<Vec<f64>> = (0..100).map(|i| vec![f64::from(i).powf(1.3)]).collect();
        let names: Vec<String> = (0..100).map(|i| i.to_string()).collect();
        let layout = Layout::of(&Dendrogram::ward(&points), &names);
        assert_eq!(layout.leaves.len(), TRUNCATED_LEAVES);
        assert_eq!(layout.links.len(), TRUNCATED_LEAVES - 1);
        // The shown leaves account for every fighter exactly once.
        assert_eq!(layout.leaves.iter().map(|l| l.fighters).sum::<usize>(), 100);
    }
}
