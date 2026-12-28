# How additional gradient passes affect six simulated structures

Each row compares fits to the same training data with the same starting
seed. See the [experimental design](README.md#do-further-passes-recover-the-structure)
and [all 972 results](refinement.csv). There is one true geometry per row
label. Variations between draws measure the effect of initialization and,
in the noisy cases, measurement noise for that geometry.

The columns **0**, **4** and **32** give the median error for each limit
on additional passes. A run can stop earlier. **Δ4** and **Δ32** give
the median of the individual differences from zero extra passes. A
negative difference means lower error. **Wins** counts strict decreases
from that same baseline. Ties earn no credit.

- `fitted`, `validation` and `clean` give the mean squared difference in
  k²χ between the prediction and the training measurement, an independent
  noise realization, and the noiseless signal respectively. With wavenumber
  k in Å⁻¹ and dimensionless χ the squared differences are in Å⁻⁴.
- `distance_rmse_A` is the root mean square error of labelled atom-pair
  distances in Å. The [calculation](depth.py) uses the nearest periodic
  image for the cubic alloy cells. The particles have no periodic images.

Run `python3 summary.py refinement` in this folder to reproduce this page.

The runs recorded 3,143 passes in total, including 0 with no radial trials.

## Noise-free control

Each comparison uses six starting seeds per structure. The training,
validation and clean signals coincide, so only one spectral error appears.

| Structure | Error | 0 | 4 | 32 | Δ4 | Δ32 | Wins 4 | Wins 32 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Cu8Pd24-ordered | `fitted` | 7.7661e-05 | 3.3249e-05 | 3.3249e-05 | -4.935e-05 | -4.935e-05 | 6 | 6 |
| Cu8Pd24-ordered | `distance_rmse_A` | 0.025438 | 0.025531 | 0.025531 | +5.974e-05 | +5.974e-05 | 2 | 2 |
| Cu8Pd24-random | `fitted` | 0.0014664 | 4.9787e-05 | 4.9787e-05 | -0.001351 | -0.001351 | 6 | 6 |
| Cu8Pd24-random | `distance_rmse_A` | 0.026304 | 0.024889 | 0.024889 | -0.0002553 | -0.0002553 | 5 | 5 |
| Cu13-cuboctahedron | `fitted` | 0.0090099 | 5.7487e-07 | 5.0644e-07 | -0.009009 | -0.009009 | 6 | 6 |
| Cu13-cuboctahedron | `distance_rmse_A` | 0.024828 | 0.028643 | 0.028318 | +0.003816 | +0.003491 | 1 | 1 |
| Cu13-icosahedron | `fitted` | 0.00029501 | 2.3209e-05 | 2.3209e-05 | -0.0002579 | -0.0002579 | 6 | 6 |
| Cu13-icosahedron | `distance_rmse_A` | 0.02593 | 0.029624 | 0.029624 | +0.004271 | +0.004271 | 0 | 0 |
| Cu19-octahedron | `fitted` | 0.00012284 | 1.1583e-06 | 8.402e-07 | -0.0001216 | -0.0001223 | 6 | 6 |
| Cu19-octahedron | `distance_rmse_A` | 0.028312 | 0.028131 | 0.027911 | -0.0007129 | -0.0007002 | 4 | 5 |
| Cu19-double-icosahedron | `fitted` | 2.6268e-05 | 3.2154e-06 | 3.2154e-06 | -2.304e-05 | -2.304e-05 | 6 | 6 |
| Cu19-double-icosahedron | `distance_rmse_A` | 0.02364 | 0.026937 | 0.026937 | +0.003302 | +0.003302 | 0 | 0 |

## Noise standard deviation of 0.005 Å⁻² in k²χ

Each comparison uses 24 pairs of training and validation draws per structure.

| Structure | Error | 0 | 4 | 32 | Δ4 | Δ32 | Wins 4 | Wins 32 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Cu8Pd24-ordered | `fitted` | 0.00010406 | 5.7646e-05 | 5.7646e-05 | -4.337e-05 | -4.337e-05 | 24 | 24 |
| Cu8Pd24-ordered | `validation` | 0.00010877 | 5.9418e-05 | 5.9418e-05 | -4.923e-05 | -4.923e-05 | 24 | 24 |
| Cu8Pd24-ordered | `clean` | 7.3934e-05 | 3.4974e-05 | 3.4974e-05 | -4.097e-05 | -4.097e-05 | 24 | 24 |
| Cu8Pd24-ordered | `distance_rmse_A` | 0.025621 | 0.025823 | 0.025823 | +0.0001463 | +0.0001463 | 8 | 8 |
| Cu8Pd24-random | `fitted` | 0.00056583 | 0.00010212 | 9.2611e-05 | -0.0004577 | -0.0004577 | 24 | 24 |
| Cu8Pd24-random | `validation` | 0.00060338 | 0.00010507 | 9.787e-05 | -0.0004746 | -0.0004746 | 24 | 24 |
| Cu8Pd24-random | `clean` | 0.00055993 | 8.1493e-05 | 7.421e-05 | -0.0004507 | -0.0004507 | 24 | 24 |
| Cu8Pd24-random | `distance_rmse_A` | 0.025893 | 0.025454 | 0.025454 | -0.0002865 | -0.0001758 | 17 | 15 |
| Cu13-cuboctahedron | `fitted` | 0.0096823 | 2.4839e-05 | 2.4259e-05 | -0.009653 | -0.009654 | 24 | 24 |
| Cu13-cuboctahedron | `validation` | 0.0095983 | 2.5276e-05 | 2.5329e-05 | -0.009574 | -0.009574 | 24 | 24 |
| Cu13-cuboctahedron | `clean` | 0.0095668 | 2.5428e-06 | 2.4066e-06 | -0.009564 | -0.009564 | 24 | 24 |
| Cu13-cuboctahedron | `distance_rmse_A` | 0.026328 | 0.030619 | 0.031167 | +0.004542 | +0.004449 | 4 | 4 |
| Cu13-icosahedron | `fitted` | 0.00030428 | 3.1373e-05 | 3.1363e-05 | -0.0002696 | -0.0002696 | 24 | 24 |
| Cu13-icosahedron | `validation` | 0.00031247 | 4.016e-05 | 3.7164e-05 | -0.0002534 | -0.0002534 | 24 | 24 |
| Cu13-icosahedron | `clean` | 0.00028005 | 1.2828e-05 | 1.1915e-05 | -0.0002672 | -0.0002672 | 24 | 24 |
| Cu13-icosahedron | `distance_rmse_A` | 0.026767 | 0.029487 | 0.029658 | +0.002897 | +0.002897 | 1 | 1 |
| Cu19-octahedron | `fitted` | 0.00013221 | 2.3338e-05 | 2.2143e-05 | -0.0001094 | -0.0001103 | 24 | 24 |
| Cu19-octahedron | `validation` | 0.00012863 | 2.9607e-05 | 2.8859e-05 | -0.0001002 | -0.0001008 | 24 | 24 |
| Cu19-octahedron | `clean` | 0.00011282 | 2.9338e-06 | 2.3308e-06 | -0.0001111 | -0.0001113 | 24 | 24 |
| Cu19-octahedron | `distance_rmse_A` | 0.030766 | 0.029561 | 0.02952 | -0.001003 | -0.0008122 | 18 | 18 |
| Cu19-double-icosahedron | `fitted` | 5.5056e-05 | 2.6342e-05 | 2.6342e-05 | -2.799e-05 | -2.799e-05 | 24 | 24 |
| Cu19-double-icosahedron | `validation` | 5.363e-05 | 2.7426e-05 | 2.7145e-05 | -2.536e-05 | -2.603e-05 | 24 | 24 |
| Cu19-double-icosahedron | `clean` | 3.0891e-05 | 4.7296e-06 | 4.8279e-06 | -2.641e-05 | -2.645e-05 | 24 | 24 |
| Cu19-double-icosahedron | `distance_rmse_A` | 0.024088 | 0.028685 | 0.028894 | +0.004358 | +0.00463 | 0 | 0 |

### What changed when the pass limit increased from 4 to 32?

Each cell counts **lower / equal / higher** errors in 24 matched draws.
An early stop can give identical results at both limits.

| Structure | Training | Validation | Noiseless signal | Pair distances |
|---|---:|---:|---:|---:|
| Cu8Pd24-ordered | 0 / 24 / 0 | 0 / 24 / 0 | 0 / 24 / 0 | 0 / 24 / 0 |
| Cu8Pd24-random | 6 / 18 / 0 | 6 / 18 / 0 | 5 / 18 / 1 | 2 / 18 / 4 |
| Cu13-cuboctahedron | 17 / 7 / 0 | 10 / 7 / 7 | 11 / 7 / 6 | 13 / 7 / 4 |
| Cu13-icosahedron | 5 / 19 / 0 | 5 / 19 / 0 | 5 / 19 / 0 | 4 / 19 / 1 |
| Cu19-octahedron | 18 / 6 / 0 | 13 / 6 / 5 | 13 / 6 / 5 | 8 / 6 / 10 |
| Cu19-double-icosahedron | 7 / 17 / 0 | 4 / 17 / 3 | 5 / 17 / 2 | 2 / 17 / 5 |

## Noise standard deviation of 0.05 Å⁻² in k²χ

Each comparison uses 24 pairs of training and validation draws per structure.

| Structure | Error | 0 | 4 | 32 | Δ4 | Δ32 | Wins 4 | Wins 32 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Cu8Pd24-ordered | `fitted` | 0.0024483 | 0.0023698 | 0.0023593 | -6.854e-05 | -6.964e-05 | 23 | 23 |
| Cu8Pd24-ordered | `validation` | 0.0026288 | 0.0026554 | 0.0026606 | -2.106e-05 | -1.102e-05 | 13 | 13 |
| Cu8Pd24-ordered | `clean` | 0.00016961 | 0.00016306 | 0.00016401 | -1.996e-05 | -2.134e-05 | 15 | 15 |
| Cu8Pd24-ordered | `distance_rmse_A` | 0.02559 | 0.026091 | 0.026183 | +0.0001801 | +0.0002256 | 8 | 7 |
| Cu8Pd24-random | `fitted` | 0.0035181 | 0.0024382 | 0.0024166 | -0.0008493 | -0.0009022 | 24 | 24 |
| Cu8Pd24-random | `validation` | 0.0036401 | 0.0030596 | 0.003048 | -0.0007075 | -0.0007369 | 22 | 22 |
| Cu8Pd24-random | `clean` | 0.00094657 | 0.00033819 | 0.00030603 | -0.0006736 | -0.0007172 | 23 | 23 |
| Cu8Pd24-random | `distance_rmse_A` | 0.026012 | 0.026103 | 0.026181 | +4.154e-05 | +4.154e-05 | 11 | 11 |
| Cu13-cuboctahedron | `fitted` | 0.011544 | 0.0022684 | 0.0022684 | -0.009411 | -0.009411 | 24 | 24 |
| Cu13-cuboctahedron | `validation` | 0.011987 | 0.0025124 | 0.0025269 | -0.00954 | -0.009522 | 24 | 23 |
| Cu13-cuboctahedron | `clean` | 0.0094832 | 0.00014468 | 0.00015092 | -0.009393 | -0.009389 | 24 | 24 |
| Cu13-cuboctahedron | `distance_rmse_A` | 0.026235 | 0.032798 | 0.034488 | +0.007035 | +0.007547 | 4 | 3 |
| Cu13-icosahedron | `fitted` | 0.0034539 | 0.0023802 | 0.0023504 | -0.0009699 | -0.0009699 | 24 | 24 |
| Cu13-icosahedron | `validation` | 0.0035026 | 0.0025259 | 0.0025259 | -0.0005283 | -0.0005283 | 24 | 24 |
| Cu13-icosahedron | `clean` | 0.00086602 | 0.000246 | 0.00025535 | -0.0006643 | -0.0006643 | 24 | 23 |
| Cu13-icosahedron | `distance_rmse_A` | 0.02606 | 0.029063 | 0.029063 | +0.001909 | +0.001983 | 2 | 3 |
| Cu19-octahedron | `fitted` | 0.0026092 | 0.0022468 | 0.0022226 | -0.0002401 | -0.0002434 | 24 | 24 |
| Cu19-octahedron | `validation` | 0.0025849 | 0.0024848 | 0.0024954 | -4.839e-05 | -3.977e-05 | 13 | 13 |
| Cu19-octahedron | `clean` | 0.00019642 | 0.00020813 | 0.00021568 | +3.991e-05 | +4.352e-05 | 9 | 9 |
| Cu19-octahedron | `distance_rmse_A` | 0.030759 | 0.034087 | 0.034676 | +0.00337 | +0.003974 | 1 | 2 |
| Cu19-double-icosahedron | `fitted` | 0.0023561 | 0.0023263 | 0.0023263 | -2.845e-05 | -3.118e-05 | 20 | 20 |
| Cu19-double-icosahedron | `validation` | 0.0026566 | 0.0027094 | 0.0027336 | +0 | +0 | 10 | 10 |
| Cu19-double-icosahedron | `clean` | 0.00013305 | 0.0001457 | 0.0001457 | +0 | +0 | 9 | 9 |
| Cu19-double-icosahedron | `distance_rmse_A` | 0.024211 | 0.028554 | 0.028554 | +0.004263 | +0.004263 | 0 | 0 |

### What changed when the pass limit increased from 4 to 32?

Each cell counts **lower / equal / higher** errors in 24 matched draws.
An early stop can give identical results at both limits.

| Structure | Training | Validation | Noiseless signal | Pair distances |
|---|---:|---:|---:|---:|
| Cu8Pd24-ordered | 8 / 16 / 0 | 5 / 16 / 3 | 4 / 16 / 4 | 0 / 16 / 8 |
| Cu8Pd24-random | 9 / 15 / 0 | 6 / 15 / 3 | 8 / 15 / 1 | 2 / 15 / 7 |
| Cu13-cuboctahedron | 18 / 6 / 0 | 3 / 6 / 15 | 2 / 6 / 16 | 6 / 6 / 12 |
| Cu13-icosahedron | 9 / 15 / 0 | 5 / 15 / 4 | 3 / 15 / 6 | 6 / 15 / 3 |
| Cu19-octahedron | 19 / 5 / 0 | 3 / 5 / 16 | 6 / 5 / 13 | 4 / 5 / 15 |
| Cu19-double-icosahedron | 2 / 22 / 0 | 0 / 22 / 2 | 0 / 22 / 2 | 0 / 22 / 2 |
