//! Fighters on the first two principal components, coloured by archetype.

use std::path::Path;

use plotters::coord::Shift;
use plotters::prelude::*;
use plotters::style::text_anchor::{HPos, Pos, VPos};

use super::{Drawn, FONT, cluster_colour};
use crate::analysis::Archetypes;

const WIDTH: u32 = 1280;
/// Canvas height, unless the legend needs more.
const MIN_HEIGHT: u32 = 760;
/// Width of the plot; the rest of the canvas holds the legend.
const PLOT_WIDTH: u32 = 880;
/// Where the first legend entry is centred.
const LEGEND_TOP: i32 = 108;
/// Vertical space per legend entry (two text lines plus a gap).
const LEGEND_ENTRY: i32 = 48;

pub(super) fn draw(path: &Path, archetypes: &Archetypes) -> Drawn {
    let legend_height = LEGEND_TOP + LEGEND_ENTRY * archetypes.profiles.len() as i32;
    let size = (WIDTH, MIN_HEIGHT.max(legend_height as u32));
    let root = SVGBackend::new(path, size).into_drawing_area();
    root.fill(&WHITE)?;
    let (plot, legend) = root.split_horizontally(PLOT_WIDTH);
    draw_points(&plot, archetypes)?;
    draw_legend(&legend, archetypes)?;
    root.present()?;
    Ok(())
}

fn draw_points(area: &DrawingArea<SVGBackend<'_>, Shift>, archetypes: &Archetypes) -> Drawn {
    let (x_range, y_range) = padded_bounds(&archetypes.projection);
    let [pc1, pc2] = archetypes.projection_variance.map(|v| v * 100.0);
    let mut chart = ChartBuilder::on(area)
        .caption("Fighter archetypes: PCA projection", (FONT, 22))
        .margin(16)
        .x_label_area_size(44)
        .y_label_area_size(56)
        .build_cartesian_2d(x_range, y_range)?;
    chart
        .configure_mesh()
        .x_desc(format!("PC1 ({pc1:.1}% of variance)"))
        .y_desc(format!("PC2 ({pc2:.1}% of variance)"))
        .light_line_style(WHITE.mix(0.0))
        .draw()?;
    for profile in &archetypes.profiles {
        let colour = cluster_colour(profile.cluster);
        let members = archetypes
            .projection
            .iter()
            .zip(&archetypes.labels)
            .filter(|(_, label)| **label == profile.cluster)
            .map(|(p, _)| Circle::new((p[0], p[1]), 3, colour.mix(0.75).filled()));
        chart.draw_series(members)?;
    }
    Ok(())
}

/// One entry per archetype: a swatch, the cluster number and size, and the
/// archetype label on the line below.
fn draw_legend(area: &DrawingArea<SVGBackend<'_>, Shift>, archetypes: &Archetypes) -> Drawn {
    let heading = TextStyle::from((FONT, 15).into_font()).pos(Pos::new(HPos::Left, VPos::Center));
    let title = TextStyle::from((FONT, 14).into_font()).pos(Pos::new(HPos::Left, VPos::Center));
    let muted = BLACK.mix(0.7);
    let detail = TextStyle::from((FONT, 13).into_font())
        .color(&muted)
        .pos(Pos::new(HPos::Left, VPos::Center));
    area.draw(&Text::new("Archetypes", (24, 72), &heading))?;
    for (i, profile) in archetypes.profiles.iter().enumerate() {
        let y = LEGEND_TOP + LEGEND_ENTRY * i as i32;
        area.draw(&Circle::new(
            (30, y),
            6,
            cluster_colour(profile.cluster).filled(),
        ))?;
        let name = format!("Cluster {} ({} fighters)", profile.cluster, profile.size);
        area.draw(&Text::new(name, (46, y), &title))?;
        area.draw(&Text::new(profile.label.as_str(), (46, y + 18), &detail))?;
    }
    Ok(())
}

/// Axis ranges covering every point with a 5% margin (a unit range when the
/// points are all equal).
fn padded_bounds(points: &[[f64; 2]]) -> (std::ops::Range<f64>, std::ops::Range<f64>) {
    let axis = |i: usize| {
        let (lo, hi) = points
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p[i]), hi.max(p[i]))
            });
        let pad = ((hi - lo) * 0.05).max(0.5);
        (lo - pad)..(hi + pad)
    };
    (axis(0), axis(1))
}
