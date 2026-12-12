include("state_space_step.jl")
include("pi_step.jl")

A = [1.0 0.1; 0.0 1.0]
b = [0.005, 0.1]
x = [1.0, 0.5]
next = state_space_step(A, b, x, 2.0)
@assert all(isapprox.(next, [1.06, 0.70]; atol=1e-12, rtol=0))
println("Next state = ", next)

cases = (
    ("nominal", (0.0, 0.5, 0.01, 2.0, 8.0, 2.0), (0.04, 1.04)),
    ("hold", (0.25, 1.0, 0.1, 2.0, 8.0, 1.0), (0.25, 1.0)),
    ("unwind", (2.0, -0.25, 0.1, 2.0, 8.0, 1.0), (1.80, 1.0)),
)

for (label, inputs, expected) in cases
    result = pi_step(inputs...)
    @assert all(isapprox.(result, expected; atol=1e-12, rtol=0))
    println(label, " (integral, output) = ", result)
end
