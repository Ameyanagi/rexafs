//! Release timing probe for the synthetic copper example in fixes.md.
//! Run from the repository root so both builds use the same FEFF path.
//! Each line reports fit space, elapsed nanoseconds, amplitude, energy shift
//! in eV, chi-square and the covariance matrix in parameter order.
use rexafs::xafs::fitting::*;
use std::time::Instant;

fn main() {
    let path = feffpath(
        "crates/rexafs/tests/testfiles/feffcu01.dat",
        FeffFlavor::Feff85L,
    )
    .unwrap()
    .set_s02("amp")
    .set_e0("de0");
    let mut data = FeffFitDataset::new()
        .epsilon_k(0.002)
        .krange(2., 11.)
        .rrange(1., 3.)
        .kweights(&[1., 2.])
        .add_path(path);
    data.k.resize_vertically_mut(281, 0.);
    for (i, k) in data.k.iter_mut().enumerate() {
        *k = i as f64 * 0.05;
    }
    let mut vars = FitVariables::new();
    vars.insert("amp", FitVariable::new(0.9, true));
    vars.insert("de0", FitVariable::new(1.2, true));
    data.chi = ff2chi(&data.paths, &vars, &data.k).unwrap().chi;
    for (k, v) in data.k.iter().zip(data.chi.iter_mut()) {
        *v += 0.001 * (2.5 * k).sin();
    }
    vars.insert("amp", FitVariable::new(0.95, true));
    vars.insert("de0", FitVariable::new(1., true));
    let options = FeffFitOptions::trust_region();
    for space in [FitSpace::K, FitSpace::R, FitSpace::Q] {
        data.transform.fitspace = space;
        for iteration in 0..6 {
            let start = Instant::now();
            let fit =
                feffit_joint_with_options(std::slice::from_ref(&data), &vars, &options).unwrap();
            let ns = start.elapsed().as_nanos();
            if iteration > 0 {
                println!(
                    "{space:?} {ns} {} {} {} {:?}",
                    fit.variables.get("amp").unwrap().value,
                    fit.variables.get("de0").unwrap().value,
                    fit.chi_square,
                    fit.covariance.unwrap()
                );
            }
        }
    }
}
