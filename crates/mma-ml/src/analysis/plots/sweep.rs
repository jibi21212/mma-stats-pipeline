//! Choosing k: silhouette (left axis) and k-means inertia (right axis).

use std::path::Path;

use plotters::prelude::*;

use super::{Drawn, FONT, PALETTE};
use crate::analysis::archetypes::SweepPoint;

const SIZE: (u32, u32) = (900, 560);

pub(super) fn draw(path: &Path, sweep: &[SweepPoint], chosen_k: usize) -> Drawn {
    let root = SVGBackend::new(path, SIZE).into_drawing_area();
    root.fill(&WHITE)?;
    if sweep.is_empty() {
        root.draw(&Text::new(
            "Too few fighters to sweep k.",
            (40, 40),
            (FONT, 18).into_font(),
        ))?;
        root.present()?;
        return Ok(());
    }
    let (silhouette_colour, inertia_colour) = (PALETTE[0], PALETTE[3]);
    let first_k = sweep[0].k.min(chosen_k);
    let last_k = sweep[sweep.len() - 1].k.max(chosen_k);
    let ks = (first_k as f64 - 0.5)..(last_k as f64 + 0.5);
    let silhouettes: Vec<(f64, f64)> = sweep
        .iter()
        .filter_map(|p| p.silhouette.map(|s| (p.k as f64, s)))
        .collect();
    let inertias: Vec<(f64, f64)> = sweep.iter().map(|p| (p.k as f64, p.inertia)).collect();

    let mut chart = ChartBuilder::on(&root)
        .caption(
            "Choosing k: silhouette score and inertia (elbow)",
            (FONT, 22),
        )
        .margin(16)
        .x_label_area_size(44)
        .y_label_area_size(64)
        .right_y_label_area_size(80)
        .build_cartesian_2d(ks.clone(), span(silhouettes.iter().map(|p| p.1)))?
        .set_secondary_coord(ks, span(inertias.iter().map(|p| p.1)));
    chart
        .configure_mesh()
        .x_desc("k (number of clusters)")
        .y_desc("silhouette score")
        .x_labels(sweep.len() + 1)
        .x_label_formatter(&|k| format!("{k:.0}"))
        .y_label_formatter(&|v| format!("{v:.3}"))
        .light_line_style(WHITE.mix(0.0))
        .draw()?;
    chart
        .configure_secondary_axes()
        .y_desc("inertia")
        .y_label_formatter(&|v| format!("{v:.0}"))
        .draw()?;

    let chosen = chosen_k as f64;
    let (lo, hi) = (chart.y_range().start, chart.y_range().end);
    chart
        .draw_series(LineSeries::new(
            [(chosen, lo), (chosen, hi)],
            PALETTE[2].stroke_width(2),
        ))?
        .label(format!("chosen k = {chosen_k}"))
        .legend(|(x, y)| PathElement::new([(x, y), (x + 18, y)], PALETTE[2].stroke_width(2)));
    chart
        .draw_series(LineSeries::new(
            silhouettes.clone(),
            silhouette_colour.stroke_width(2),
        ))?
        .label("silhouette")
        .legend(move |(x, y)| {
            PathElement::new([(x, y), (x + 18, y)], silhouette_colour.stroke_width(2))
        });
    chart.draw_series(
        silhouettes
            .iter()
            .map(|&p| Circle::new(p, 4, silhouette_colour.filled())),
    )?;
    chart
        .draw_secondary_series(LineSeries::new(
            inertias.clone(),
            inertia_colour.stroke_width(2),
        ))?
        .label("inertia")
        .legend(move |(x, y)| {
            PathElement::new([(x, y), (x + 18, y)], inertia_colour.stroke_width(2))
        });
    chart.draw_secondary_series(inertias.iter().map(|&p| {
        EmptyElement::at(p) + Rectangle::new([(-4, -4), (4, 4)], inertia_colour.filled())
    }))?;
    chart
        .configure_series_labels()
        .position(SeriesLabelPosition::UpperRight)
        .background_style(WHITE.mix(0.85))
        .border_style(BLACK.mix(0.3))
        .label_font((FONT, 13))
        .draw()?;
    root.present()?;
    Ok(())
}

/// A range around the values with 8% headroom (a unit range when constant
/// or empty).
fn span(values: impl Iterator<Item = f64>) -> std::ops::Range<f64> {
    let (lo, hi) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
        (lo.min(v), hi.max(v))
    });
    if !lo.is_finite() {
        return 0.0..1.0;
    }
    let pad = ((hi - lo) * 0.08).max(1e-3 * hi.abs().max(1.0));
    (lo - pad)..(hi + pad)
}
