//! Bounded search with a nonlinear two-leg response and the local Cartesian
//! derivative of selected longer paths. ReFEFF 0.6 exposes the radial
//! loss and its gradient, but its solver accepts only a fixed target.
use crate::xafs::rmc::{accelerated::PathJacobian, geometry::distance};
use ::refeff::{
    core::execution,
    exafs_gradient::{GradientError, GradientFit, GradientOptions, SingleScatteringModel},
};
use nalgebra::DVector;

type Point = [f64; 3];

// Descent subtracts this vector. At the displacement limit, keep tangential
// and inward motion. Match ReFEFF's roundoff tolerance so normalizing a
// residual from a blocked radial step cannot turn it into a fresh trial.
fn project(g: &mut Point, x: Point, origin: Point, bound: f64) {
    let r = distance(x, origin);
    let scale = origin.into_iter().map(f64::abs).fold(bound, f64::max);
    if r == 0. || bound - r > 16. * f64::EPSILON * scale {
        return;
    }
    let normal: Point = std::array::from_fn(|a| (x[a] - origin[a]) / r);
    let radial = (0..3).map(|a| normal[a] * g[a]).sum::<f64>();
    if radial < 0. {
        for a in 0..3 {
            g[a] -= radial * normal[a];
        }
        if distance(*g, [0.; 3]) <= 8. * f64::EPSILON * radial.abs() {
            *g = [0.; 3];
        }
    }
}

pub(super) struct LocalFit<'a> {
    pub radial: &'a SingleScatteringModel,
    pub multiple: &'a PathJacobian,
    pub anchor: &'a [Point],
    pub target: &'a [f64],
}

impl LocalFit<'_> {
    fn adjusted_target(&self, x: &[Point]) -> Vec<f64> {
        let mut adjusted = self.target.to_vec();
        self.multiple.shift(x, self.anchor, &mut adjusted);
        adjusted
    }

    pub fn loss(&self, x: &[Point]) -> Result<f64, GradientError> {
        let predicted = self.radial.predict(x)?;
        Ok(predicted
            .iter()
            .zip(self.adjusted_target(x))
            .map(|(v, t)| (v - t).powi(2))
            .sum())
    }

    pub fn loss_gradient(&self, x: &[Point]) -> Result<(f64, Vec<Point>), GradientError> {
        let adjusted = self.adjusted_target(x);
        let (loss, mut gradient) = self.radial.loss_gradient(x, &adjusted)?;
        let mut residual = self.radial.predict(x)?;
        for (r, t) in residual.iter_mut().zip(adjusted) {
            *r -= t;
        }
        self.multiple.add_gradient(&residual, &mut gradient);
        if !gradient.iter().flatten().all(|g| g.is_finite()) {
            return Err(GradientError::NonFiniteResult);
        }
        Ok((loss, gradient))
    }

    pub fn refine(
        &self,
        reference: &[Point],
        start: &[Point],
        movable: &[bool],
        bound: f64,
        options: &GradientOptions,
        mut progress: impl FnMut(&GradientFit),
    ) -> Result<GradientFit, GradientError> {
        if self.multiple.paths == 0 {
            return self.radial.refine_with_progress(
                reference,
                start,
                movable,
                bound,
                self.target,
                options,
                progress,
            );
        }
        for (atom, (&x, &origin)) in start.iter().zip(reference).enumerate() {
            if !movable[atom] && x != origin {
                return Err(GradientError::FixedAtomMoved { atom });
            }
            if distance(x, origin) > bound {
                return Err(GradientError::StartOutsideBound { atom, limit: bound });
            }
        }
        let evaluate = |x: &[Point]| {
            let (loss, mut gradient) = self.loss_gradient(x)?;
            for (i, g) in gradient.iter_mut().enumerate() {
                if movable[i] {
                    project(g, x[i], reference[i], bound);
                } else {
                    *g = [0.; 3];
                }
            }
            Ok::<_, GradientError>((loss, DVector::from_vec(gradient.into_flattened())))
        };
        let (loss, mut gradient) = evaluate(start)?;
        let mut fit = GradientFit {
            positions: start.to_vec(),
            loss,
            steps: 0,
            accepted_steps: 0,
        };
        progress(&fit);

        // Limited-memory BFGS. Keep only accepted positive-curvature updates.
        // A backtrack consumes one trial. Never extrapolate beyond the
        // displacement sphere of any original atom, even on a later pass.
        let mut memory = Vec::<Secant>::with_capacity(5);
        let mut trial = fit.positions.clone();
        let mut scale = 1.;
        while fit.steps < options.max_steps
            && scale > 1e-6
            && options.target_loss.is_none_or(|goal| fit.loss > goal)
        {
            execution::checkpoint()?;
            let mut direction = gradient.clone();
            for pair in memory.iter_mut().rev() {
                pair.alpha = pair.step.dot(&direction) / pair.curvature;
                direction.axpy(-pair.alpha, &pair.change, 1.);
            }
            if let Some(pair) = memory.last() {
                direction *= pair.curvature / pair.change.norm_squared();
                for pair in &memory {
                    let beta = pair.change.dot(&direction) / pair.curvature;
                    direction.axpy(pair.alpha - beta, &pair.step, 1.);
                }
            }
            let mut peak = 0f64;
            for (i, g) in direction
                .as_mut_slice()
                .as_chunks_mut::<3>()
                .0
                .iter_mut()
                .enumerate()
            {
                // The inverse Hessian can reintroduce blocked components.
                project(g, fit.positions[i], reference[i], bound);
                peak = peak.max(distance(*g, [0.; 3]));
            }
            if peak == 0. || gradient.dot(&direction) <= 0. {
                if memory.is_empty() {
                    break;
                }
                memory.clear();
                continue;
            }
            let step = scale
                * if memory.is_empty() {
                    options.step_size / peak
                } else {
                    (2. * options.step_size / peak).min(1.)
                };
            for (i, point) in trial.iter_mut().enumerate() {
                let origin = reference[i];
                *point = std::array::from_fn(|a| fit.positions[i][a] - step * direction[3 * i + a]);
                let r = distance(*point, origin);
                if r > bound {
                    let margin =
                        8. * f64::EPSILON * origin.into_iter().map(f64::abs).fold(bound, f64::max);
                    let ratio = (bound - margin).max(0.) / r;
                    for a in 0..3 {
                        point[a] = origin[a] + ratio * (point[a] - origin[a]);
                    }
                }
            }
            if trial == fit.positions {
                break;
            }
            fit.steps += 1;
            match evaluate(&trial) {
                Ok((value, next)) if value < fit.loss => {
                    let step = DVector::from_iterator(
                        gradient.len(),
                        trial
                            .iter()
                            .flatten()
                            .zip(fit.positions.iter().flatten())
                            .map(|(a, b)| a - b),
                    );
                    let change = &next - &gradient;
                    let curvature = step.dot(&change);
                    if curvature > 1e-12 * step.norm() * change.norm() {
                        if memory.len() == 5 {
                            memory.remove(0);
                        }
                        memory.push(Secant {
                            step,
                            change,
                            curvature,
                            alpha: 0.,
                        });
                    }
                    fit.accepted_steps += 1;
                    fit.loss = value;
                    gradient = next;
                    std::mem::swap(&mut fit.positions, &mut trial);
                    scale = 1.;
                }
                Ok(_)
                | Err(GradientError::BelowMinimum { .. } | GradientError::CoincidentPair { .. }) => {
                    scale *= 0.5;
                }
                Err(e) => return Err(e),
            }
            progress(&fit);
        }
        Ok(fit)
    }
}

struct Secant {
    step: DVector<f64>,
    change: DVector<f64>,
    curvature: f64,
    alpha: f64,
}
