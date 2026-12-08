//! SVG charts of the analysis, drawn with `plotters`.

mod dendrogram;
mod heatmap;
mod scatter;
mod sweep;

use std::path::{Path, PathBuf};

use plotters::style::RGBColor;

use super::Analysis;
use super::error::{AnalysisError, Result};

/// Fighters on the first two principal components, coloured by archetype.
pub const PCA_SCATTER: &str = "pca_scatter.svg";
/// The Ward merge tree.
pub const DENDROGRAM: &str = "dendrogram.svg";
/// Silhouette and inertia against k.
pub const SILHOUETTE: &str = "silhouette.svg";
/// The Pearson correlation matrix.
pub const CORRELATION_HEATMAP: &str = "correlation_heatmap.svg";

/// What a chart-drawing function returns; any backend error is boxed.
type Drawn = std::result::Result<(), Box<dyn std::error::Error>>;

/// Font family used by every chart.
const FONT: &str = "sans-serif";

/// A twenty-colour categorical palette (cluster `i` gets entry `i % 20`):
/// ten strong colours, then a lighter shade of each.
const PALETTE: [RGBColor; 20] = [
    RGBColor(31, 119, 180),
    RGBColor(255, 127, 14),
    RGBColor(44, 160, 44),
    RGBColor(214, 39, 40),
    RGBColor(148, 103, 189),
    RGBColor(140, 86, 75),
    RGBColor(227, 119, 194),
    RGBColor(127, 127, 127),
    RGBColor(188, 189, 34),
    RGBColor(23, 190, 207),
    RGBColor(174, 199, 232),
    RGBColor(255, 187, 120),
    RGBColor(152, 223, 138),
    RGBColor(255, 152, 150),
    RGBColor(197, 176, 213),
    RGBColor(196, 156, 148),
    RGBColor(247, 182, 210),
    RGBColor(199, 199, 199),
    RGBColor(219, 219, 141),
    RGBColor(158, 218, 229),
];

fn cluster_colour(cluster: usize) -> RGBColor {
    PALETTE[cluster % PALETTE.len()]
}

/// Renders every chart into `dir` and returns the written paths.
pub fn render_all(analysis: &Analysis, dir: &Path) -> Result<Vec<PathBuf>> {
    let a = &analysis.archetypes;
    let names = analysis.matrix.names();
    Ok(vec![
        render(&dir.join(PCA_SCATTER), |p| scatter::draw(p, a))?,
        render(&dir.join(DENDROGRAM), |p| {
            dendrogram::draw(p, &a.dendrogram, names)
        })?,
        render(&dir.join(SILHOUETTE), |p| sweep::draw(p, &a.sweep, a.k))?,
        render(&dir.join(CORRELATION_HEATMAP), |p| {
            heatmap::draw(p, &analysis.pearson)
        })?,
    ])
}

fn render(path: &Path, draw: impl FnOnce(&Path) -> Drawn) -> Result<PathBuf> {
    draw(path).map_err(|e| AnalysisError::Plot {
        path: path.to_owned(),
        message: e.to_string(),
    })?;
    Ok(path.to_owned())
}
