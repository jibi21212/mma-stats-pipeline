//! The feature correlation matrix as a diverging heatmap.

use std::path::Path;

use plotters::prelude::*;
use plotters::style::text_anchor::{HPos, Pos, VPos};

use super::{Drawn, FONT};
use crate::analysis::correlation::CorrelationMatrix;
use crate::analysis::style::{N_STYLE, STYLE_FEATURES};

const SIZE: (u32, u32) = (1000, 900);
/// Colour of an undefined (constant-feature) cell.
const UNDEFINED: RGBColor = RGBColor(235, 235, 235);
/// The diverging scale's ends and midpoint.
const NEGATIVE: RGBColor = RGBColor(59, 76, 192);
const NEUTRAL: RGBColor = RGBColor(242, 242, 242);
const POSITIVE: RGBColor = RGBColor(180, 4, 38);
/// Colour-bar geometry, in pixels.
const BAR_WIDTH: i32 = 18;
const BAR_STEPS: i32 = 100;

pub(super) fn draw(path: &Path, matrix: &CorrelationMatrix) -> Drawn {
    let root = SVGBackend::new(path, SIZE).into_drawing_area();
    root.fill(&WHITE)?;
    let side = N_STYLE as f64;
    let mut chart = ChartBuilder::on(&root)
        .caption(
            format!("Feature correlation heatmap ({})", matrix.method()),
            (FONT, 22),
        )
        .margin(16)
        .margin_left(170)
        .margin_bottom(150)
        .margin_right(110)
        .build_cartesian_2d(0.0..side, side..0.0)?;

    chart.draw_series((0..N_STYLE).flat_map(|row| {
        (0..N_STYLE).map(move |col| {
            let colour = matrix.get(row, col).map_or(UNDEFINED, diverging);
            let (x, y) = (col as f64, row as f64);
            Rectangle::new([(x, y), (x + 1.0, y + 1.0)], colour.filled())
        })
    }))?;

    let font = (FONT, 13).into_font();
    let row_style = TextStyle::from(font.clone()).pos(Pos::new(HPos::Right, VPos::Center));
    let column_style = TextStyle::from(font)
        .transform(FontTransform::Rotate90)
        .pos(Pos::new(HPos::Left, VPos::Center));
    for (i, feature) in STYLE_FEATURES.iter().enumerate() {
        let centre = i as f64 + 0.5;
        let (left, y) = chart.backend_coord(&(0.0, centre));
        root.draw(&Text::new(feature.name, (left - 6, y), &row_style))?;
        let (x, bottom) = chart.backend_coord(&(centre, side));
        root.draw(&Text::new(feature.name, (x, bottom + 6), &column_style))?;
    }
    draw_colour_bar(
        &root,
        chart.backend_coord(&(side, 0.0)),
        chart.backend_coord(&(side, side)),
    )?;
    root.present()?;
    Ok(())
}

/// A vertical -1..1 scale to the right of the grid.
fn draw_colour_bar(
    root: &DrawingArea<SVGBackend<'_>, plotters::coord::Shift>,
    (right, top): (i32, i32),
    (_, bottom): (i32, i32),
) -> Drawn {
    let left = right + 24;
    let height = bottom - top;
    for step in 0..BAR_STEPS {
        let y0 = top + height * step / BAR_STEPS;
        let y1 = top + height * (step + 1) / BAR_STEPS;
        let value = 1.0 - 2.0 * (f64::from(step) + 0.5) / f64::from(BAR_STEPS);
        root.draw(&Rectangle::new(
            [(left, y0), (left + BAR_WIDTH, y1)],
            diverging(value).filled(),
        ))?;
    }
    let style = TextStyle::from((FONT, 13).into_font()).pos(Pos::new(HPos::Left, VPos::Center));
    for (label, y) in [("+1", top), ("0", top + height / 2), ("-1", bottom)] {
        root.draw(&Text::new(label, (left + BAR_WIDTH + 6, y), &style))?;
    }
    root.draw(&Text::new("r", (left + 4, top - 14), &style))?;
    Ok(())
}

/// Maps `-1..=1` to blue, near-white, red.
fn diverging(value: f64) -> RGBColor {
    let t = value.clamp(-1.0, 1.0);
    let (from, to, weight) = if t < 0.0 {
        (NEUTRAL, NEGATIVE, -t)
    } else {
        (NEUTRAL, POSITIVE, t)
    };
    let mix = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * weight).round() as u8;
    RGBColor(mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_ends_and_midpoint() {
        assert_eq!(diverging(-1.0), NEGATIVE);
        assert_eq!(diverging(0.0), NEUTRAL);
        assert_eq!(diverging(1.0), POSITIVE);
        assert_eq!(diverging(7.0), POSITIVE);
    }
}
