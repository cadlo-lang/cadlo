# Cadlo, Julia, and MATLAB examples

These are two numerical control algorithms written against identical inputs. Both Cadlo files are runnable with `cadlo test`, with their cases as `test` blocks. Julia and MATLAB each have a runnable driver with assertions.

| Algorithm | Cadlo | Julia | MATLAB |
| --- | --- | --- | --- |
| Discrete state-space step | [Source](cadlo/state_space_step.cadlo) | [Source](julia/state_space_step.jl) | [Source](matlab/state_space_step.m) |
| PI step with anti-windup | [Source](cadlo/pi_step.cadlo) | [Source](julia/pi_step.jl) | [Source](matlab/pi_step.m) |

## Discrete state-space step

Advance position and velocity by one 100 ms sample, assuming acceleration stays constant during the sample. With initial position 1.0, initial velocity 0.5, and acceleration 2.0, the next state is position **1.06** and velocity **0.70**. All three versions write the update as `A * x + b * u`. Cadlo and Julia use `[a, b]` for a vector. MATLAB uses `[a; b]` to construct a column vector.

At this call Cadlo uses a `Mat<F64, 2, 2>`, two `Vec<F64, 2>` values and an `F64` scalar. The checker diagnoses a dimension mismatch at the call before evaluating the function. Run the Cadlo version with `cadlo test examples/numerical-comparison/cadlo/state_space_step.cadlo`.

## PI step with anti-windup

Take the previous integral, calculate the proportional term and a candidate integral, then clamp the output symmetrically. Hold the integral when the proposed output is outside the limit and the error would push it farther in the same direction. All three versions assume finite inputs, a positive sample period and limit, and nonnegative gains.

| Case | Expected next integral | Expected output |
| --- | ---: | ---: |
| Nominal, below the limit | 0.04 | 1.04 |
| Saturation, error pushes farther toward the limit | 0.25 | 1.00 |
| Saturation, reversed error pulls toward the allowed range | 1.80 | 1.00 |

Cadlo and Julia return the integral and command as a tuple and call `clamp` (`Math.clamp` in Cadlo). MATLAB lists both outputs in the signature and uses `min(max(...))` for scalar clipping. Each implementation carries the integral as explicit state for replay. This PI example freezes integration based on a scalar output limit. The motor pilot applies a shared voltage limit across its two current axes.

## Run the examples

From the repository root:

```text
cadlo test examples/numerical-comparison/cadlo/state_space_step.cadlo
cadlo test examples/numerical-comparison/cadlo/pi_step.cadlo
julia examples/numerical-comparison/julia/run_examples.jl
matlab -batch "addpath('examples/numerical-comparison/matlab'); run_examples"
```

See the [Julia function manual](https://docs.julialang.org/en/v1/manual/functions/), [MATLAB function syntax](https://www.mathworks.com/help/matlab/ref/function.html), and [MATLAB matrix operations](https://www.mathworks.com/help/matlab/matlab_prog/array-vs-matrix-operations.html) for the corresponding language conventions.
