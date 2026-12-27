use std::error::Error;

#[cfg(not(feature = "ndarray-compat"))]
use nalgebra::DVector as WindowArray;
#[cfg(feature = "ndarray-compat")]
use ndarray::Array1 as WindowArray;
use serde::{Deserialize, Serialize};

use super::bessel_i0;

/// Dimensionless Fourier-window families.
///
/// Windows reduce ringing at a truncated data range but also change amplitudes
/// and effective resolution. Their parameters are not interchangeable; see
/// [`ftwindow`] and the
/// [Larch window reference](https://xraypy.github.io/xraylarch/xafs_fourier.html#ftwindow-generating-fourier-transform-windows).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum FTWindow {
    #[default]
    /// Cosine-squared low/high tapers with an interior plateau; the helper default.
    Hanning,
    /// Linear low/high tapers with an interior plateau.
    Parzen,
    /// Quadratic low/high tapers with an interior plateau.
    Welch,
    /// Gaussian centered on the selected domain; `dx` is its standard deviation
    /// in axis units. Tails are evaluated over the complete supplied grid.
    Gaussian,
    /// A single sine arch across the selected domain.
    Sine,
    /// Modified Bessel window. `dx` controls both the domain and the numerical
    /// shape parameter. The unreleased rexafs implementation treats zero width
    /// as a rectangular window with both boundary samples included.
    KaiserBessel,
    /// Cosine-squared window with fractional taper geometry. Use dimensionless
    /// fractions for `dx`/`dx2`; equal numeric widths differ from ordinary Hanning.
    FHanning,
}

impl FTWindow {
    /// Construct this window on x; see `ftwindow` for units, defaults and grid assumptions.
    pub fn window(
        &self,
        x: &WindowArray<f64>,
        xmin: Option<f64>,
        xmax: Option<f64>,
        dx: Option<f64>,
        dx2: Option<f64>,
    ) -> Result<WindowArray<f64>, Box<dyn Error>> {
        ftwindow(x, xmin, xmax, dx, dx2, Some(*self))
    }
}

/// Construct a dimensionless Fourier window on the supplied axis.
///
/// For k-space, x is in Å⁻¹; for R-space, x is in Å. Missing boundaries use
/// the axis extrema, `dx` defaults to 1, `dx2` follows `dx`, and a missing family
/// uses Hanning. Ordinary taper parameters have axis units. Gaussian uses `dx`
/// as its standard deviation, Kaiser–Bessel also uses its numeric value as a
/// shape parameter, and fractional Hanning uses fractions for taper geometry.
/// No division by area or by the sum of the samples is performed.
///
/// Use a uniformly increasing axis. In the unreleased implementation, indices
/// are relative to the first coordinate. The outer taper limits are clipped to
/// the grid. An unrepresentable inner endpoint returns an error. Empty input
/// returns an empty window and a single sample returns `[1]`. Input is unchanged.
///
/// At zero width, rexafs gives Kaiser–Bessel unit weight from `xmin` through
/// `xmax` inclusive and zero elsewhere. Use zero or omit `dx2` in that case.
/// For positive widths the formulas and endpoint rounding follow the
/// [pinned Larch implementation](https://github.com/xraypy/xraylarch/blob/860d8a690c81eefb0e61dee4ca3703ef4b67e93d/larch/xafs/xafsft.py#L41).
pub fn ftwindow(
    x: &WindowArray<f64>,
    xmin: Option<f64>,
    xmax: Option<f64>,
    dx: Option<f64>,
    dx2: Option<f64>,
    window: Option<FTWindow>,
) -> Result<WindowArray<f64>, Box<dyn Error>> {
    let mut out = WindowArray::zeros(x.len());
    if x.len() < 2 {
        out.fill(1.0);
        return Ok(out);
    }

    let window = window.unwrap_or_default();
    let dx1 = dx.unwrap_or(1.0);
    let dx2 = dx2.unwrap_or(dx1);
    let first = x[0];
    let last = x[x.len() - 1];
    let xmin = xmin.unwrap_or(first);
    let xmax = xmax.unwrap_or(last);
    let xstep = (last - first) / (x.len() - 1) as f64;
    if !xstep.is_finite() || xstep <= 0.0 {
        return Err("the window grid must have finite, positive spacing".into());
    }
    if !xmin.is_finite()
        || !xmax.is_finite()
        || xmin >= xmax
        || !dx1.is_finite()
        || !dx2.is_finite()
        || dx1 < 0.0
        || dx2 < 0.0
    {
        return Err("use finite window limits with xmin < xmax and nonnegative widths".into());
    }
    let invalid_range = || {
        format!(
            "window {xmin}..{xmax} with widths {dx1} and {dx2} does not fit the available \
             grid {first}..{last}. Move the limits inside the grid or reduce the taper width."
        )
    };
    if xmin > last || xmax < first {
        return Err(invalid_range().into());
    }
    if window == FTWindow::KaiserBessel && dx1 == 0.0 {
        if dx2 != 0.0 {
            return Err("a zero-width Kaiser–Bessel window requires both widths to be zero".into());
        }
        for (weight, &value) in out.iter_mut().zip(x.iter()) {
            *weight = f64::from((xmin..=xmax).contains(&value));
        }
        if !out.iter().any(|&v| v > 0.0) {
            return Err(invalid_range().into());
        }
        return Ok(out);
    }

    let xeps = xstep * 1e-4;
    let mut x1 = first.max(xmin - dx1 / 2.0);
    let mut x2 = xmin + dx1 / 2.0 + xeps;
    let mut x3 = xmax - dx2 / 2.0 - xeps;
    let mut x4 = last.min(xmax + dx2 / 2.0);
    if window == FTWindow::FHanning {
        x2 = x1 + xeps + dx1 * (xmax - xmin) / 2.0;
        x3 = x4 - xeps - dx2.min(1.0) * (xmax - xmin) / 2.0;
    }

    // Preserve Larch's endpoint rounding and clipping, including when the
    // upper window limit extends past the final measured sample.
    let index = |value: f64| ((value - first + xeps) / xstep).trunc();
    let mut i1 = index(x1) as usize;
    let i2 = index(x2) as usize;
    let i3 = index(x3).min((x.len() - 1) as f64);
    let i4 = index(x4) as usize;
    if i2 >= x.len() || i3 < 0.0 || i1 >= x.len() || i4 >= x.len() {
        return Err(invalid_range().into());
    }
    let mut i3 = i3 as usize;
    if i1 == i2 {
        i1 = i2.saturating_sub(1);
    }
    if i3 == i4 {
        i3 = i4.saturating_sub(1).max(i2);
    }

    x1 = x[i1];
    x2 = x[i2];
    x3 = x[i3];
    x4 = x[i4];

    if x1 == x2 {
        x2 += xeps;
    }
    if x3 == x4 {
        x4 += xeps;
    }
    for i in i2..i3 {
        out[i] = 1.0;
    }

    match window {
        FTWindow::Hanning | FTWindow::FHanning => {
            for i in i1..=i2 {
                let value = (std::f64::consts::PI / 2.0 * (x[i] - x1) / (x2 - x1))
                    .sin()
                    .powi(2);
                out[i] = value;
            }
            for i in i3..=i4 {
                let value = (std::f64::consts::PI / 2.0 * (x[i] - x3) / (x4 - x3))
                    .cos()
                    .powi(2);
                out[i] = value;
            }
        }
        FTWindow::Parzen => {
            for i in i1..=i2 {
                out[i] = (x[i] - x1) / (x2 - x1);
            }
            for i in i3..=i4 {
                out[i] = 1.0 - (x[i] - x3) / (x4 - x3);
            }
        }
        FTWindow::Welch => {
            for i in i1..=i2 {
                out[i] = 1.0 - ((x[i] - x2) / (x2 - x1)).powi(2);
            }
            for i in i3..=i4 {
                out[i] = 1.0 - ((x[i] - x3) / (x4 - x3)).powi(2);
            }
        }
        FTWindow::KaiserBessel => {
            let cen = (x4 + x1) / 2.0;
            let wid = (x4 - x1) / 2.0;
            let scale = (bessel_i0::bessel_i0(dx1) - 1.0).max(1e-10);
            for (i, xv) in x.iter().enumerate() {
                let arg = (1.0 - ((*xv - cen).powi(2) / wid.powi(2))).max(0.0);
                out[i] = (bessel_i0::bessel_i0(dx1 * arg.sqrt()) - 1.0) / scale;
            }
        }
        FTWindow::Sine => {
            for i in i1..=i4 {
                out[i] = (std::f64::consts::PI * (x4 - x[i]) / (x4 - x1)).sin();
            }
        }
        FTWindow::Gaussian => {
            let dx1 = dx1.max(xeps);
            let cen = (x4 + x1) / 2.0;
            for (i, xv) in x.iter().enumerate() {
                out[i] = (-(*xv - cen).powi(2) / (2.0 * dx1.powi(2))).exp();
            }
        }
    }

    Ok(out)
}
