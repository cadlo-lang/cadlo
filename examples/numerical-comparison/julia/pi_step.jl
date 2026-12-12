function pi_step(integral, error, dt, kp, ki, limit)
    proportional = kp * error
    candidate = integral + ki * dt * error
    proposed = proportional + candidate

    pushes_high = proposed > limit && error > 0.0
    pushes_low = proposed < -limit && error < 0.0
    if pushes_high || pushes_low
        candidate = integral
    end

    output = clamp(proportional + candidate, -limit, limit)
    return candidate, output
end
