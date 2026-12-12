function state_space_step(A, b, x, u)
    return A * x + b * u
end
