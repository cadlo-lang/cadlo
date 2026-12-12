function x_next = state_space_step(A, b, x, u)
    x_next = A * x + b * u;
end
