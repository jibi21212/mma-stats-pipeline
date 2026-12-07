//! Gradient / Hessian sums per bin, the raw material of split finding.

use super::bins::Bin;

/// Summed loss derivatives over a set of rows.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GradientSums {
    /// Sum of first derivatives.
    pub gradient: f64,
    /// Sum of second derivatives.
    pub hessian: f64,
    /// Number of rows.
    pub count: usize,
}

impl GradientSums {
    /// Sums over the given rows.
    pub fn over(rows: &[usize], gradients: &[f64], hessians: &[f64]) -> Self {
        rows.iter().fold(Self::default(), |mut acc, &r| {
            acc.add(gradients[r], hessians[r]);
            acc
        })
    }

    fn add(&mut self, gradient: f64, hessian: f64) {
        self.gradient += gradient;
        self.hessian += hessian;
        self.count += 1;
    }

    /// `self - other` (the complement of a subset).
    pub fn minus(self, other: Self) -> Self {
        Self {
            gradient: self.gradient - other.gradient,
            hessian: self.hessian - other.hessian,
            count: self.count - other.count,
        }
    }

    /// `self + other`.
    pub fn plus(self, other: Self) -> Self {
        Self {
            gradient: self.gradient + other.gradient,
            hessian: self.hessian + other.hessian,
            count: self.count + other.count,
        }
    }
}

/// One feature's histogram over the rows of a tree node.
#[derive(Debug, Clone, PartialEq)]
pub struct Histogram {
    bins: Vec<GradientSums>,
}

impl Histogram {
    /// Accumulates `rows` of a binned feature column into `n_bins` buckets.
    pub fn build(
        column: &[Bin],
        rows: &[usize],
        gradients: &[f64],
        hessians: &[f64],
        n_bins: usize,
    ) -> Self {
        let mut bins = vec![GradientSums::default(); n_bins];
        for &r in rows {
            bins[usize::from(column[r])].add(gradients[r], hessians[r]);
        }
        Self { bins }
    }

    /// The per-bin sums, in bin order.
    pub fn bins(&self) -> &[GradientSums] {
        &self.bins
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_land_in_their_bins() {
        let column = [0, 2, 2, 1];
        let g = [1.0, 2.0, 3.0, 4.0];
        let h = [0.5; 4];
        let hist = Histogram::build(&column, &[0, 1, 2], &g, &h, 3);
        assert_eq!(hist.bins()[2].gradient, 5.0);
        assert_eq!(hist.bins()[1].count, 0);
        let total = GradientSums::over(&[0, 1, 2], &g, &h);
        assert_eq!(total.minus(hist.bins()[0]).gradient, 5.0);
        assert_eq!(total.count, 3);
    }
}
