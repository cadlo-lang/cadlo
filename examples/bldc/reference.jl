module BldcReference

struct CurrentState
    integral_d::Float64
    integral_q::Float64
end

function current_step(state::CurrentState, i_a, i_b, angle, target_d, target_q;
                      dt=0.0001, kp=2.0, ki=800.0, voltage_limit=24.0 / sqrt(3.0))
    # Amplitude-invariant Clarke transform for balanced phase currents.
    stationary_current = complex(i_a, (i_a + 2.0 * i_b) / sqrt(3.0))

    # Rotate into the rotor frame. Inverse Park rotates the voltage back.
    rotor = cis(angle)
    current_dq = stationary_current * conj(rotor)
    difference = complex(target_d, target_q) - current_dq
    integral = complex(state.integral_d, state.integral_q)
    candidate = integral + (ki * dt) * difference
    voltage_dq = kp * difference + candidate

    # Scale both axes together and discard the candidate integral on saturation.
    magnitude = abs(voltage_dq)
    saturated = magnitude > voltage_limit
    if saturated
        voltage_dq *= voltage_limit / magnitude
    else
        integral = candidate
    end
    voltage = voltage_dq * rotor

    return (state=CurrentState(real(integral), imag(integral)),
            i_d=real(current_dq), i_q=imag(current_dq),
            v_alpha=real(voltage), v_beta=imag(voltage), saturated=saturated)
end

const HALL_CODES = (1, 5, 4, 6, 2, 3)

function hall_step(prior, tick, code, reset)
    state = reset ? (0, -1, 0, 0) : prior
    sector, edge, interval, fault = state
    idle(next=state) = (next, 0.0, false)
    failed(reason) = idle((sector, edge, interval, reason))
    fault != 0 && return idle()
    observed = findfirst(==(code), HALL_CODES)
    isnothing(observed) && return failed(1)
    sector == 0 && return idle((observed, -1, 0, 0))
    tick < edge && return failed(4)
    if interval > 0
        deadline = widen(edge) + 2 * widen(interval)
        (tick > deadline || (tick == deadline && observed == sector)) && return failed(3)
    end

    if observed != sector
        observed == mod1(sector + 1, length(HALL_CODES)) || return failed(2)
        edge >= 0 && tick <= edge && return failed(4)
        interval, edge, sector = edge < 0 ? 0 : tick - edge, tick, observed
    end
    next = (sector, edge, interval, 0)
    interval == 0 && return idle(next)
    age = tick - edge

    angle = (sector - 1) * (π / 3) + min(age / interval, 1) * (π / 3)
    return next, angle, true
end

function initial_drive()
    return (mode=0, fault=0, start=0, last_tick=-1, hall=(0, -1, 0, 0), periods=Int64[],
            time=0, ramp=0.0, sum=0.0, q=0.0, rpm=0.0, current=CurrentState(0.0, 0.0))
end

stopped(state) = (state, (state.mode, state.fault, ntuple(_ -> 0.0, 10)..., false, false, false))

function drive_step(prior, tick, code, start, reset, valid, i_a, i_b, setpoint)
    fault(code) = stopped(merge(initial_drive(), (mode=3, fault=code)))
    reset && return stopped(initial_drive())
    (prior.mode == 3 || (prior.mode == 0 && !start)) && return stopped(prior)
    prior.mode != 0 && tick != prior.last_tick + 1 && return fault(7)
    (valid && isfinite(i_a) && isfinite(i_b)) || return fault(5)

    active = prior.mode == 0 ? merge(prior, (mode=1, start=tick)) : prior
    hall, theta, ready = hall_step(active.hall, tick, code, false)
    sector, edge, interval, hall_fault = hall
    hall_fault != 0 && return fault(hall_fault)
    periods = active.periods
    if interval > 0 && edge != active.hall[2]
        periods = [periods[max(1, length(periods) - 4):end]; interval]
    end
    rpm = isempty(periods) ? 0.0 : 25_000 * length(periods) / sum(periods)
    angle = ready ? theta : (sector - 0.5) * (π / 3)

    updated = false
    next = merge(active, (; hall, periods, rpm, last_tick=tick))
    applied = active.q
    if active.mode == 1
        age = tick - active.start
        applied = min(2.0, 0.004 * age)
        next = merge(next, (q=applied,))
        if ready && rpm >= 150
            next = merge(next, (mode=2, time=tick + 10, ramp=rpm, sum=applied))
            updated = true
        elseif age >= 5000
            return fault(6)
        end
    elseif tick >= active.time
        ramp = clamp(setpoint, active.ramp - 1.5, active.ramp + 1.5)
        error = ramp - active.rpm
        p = 0.017 * error
        integral = active.sum + 0.00021 * error
        proposed = p + integral
        if sign(error) == sign(proposed) && (proposed < 0 || proposed > 3)
            integral = active.sum
        end
        next = merge(next, (time=tick + 10, ramp, sum=integral, q=clamp(p + integral, 0.0, 3.0)))
        updated = true
    end
    current = current_step(active.current, i_a, i_b, angle, 0.0, applied)
    status = (next.mode, next.fault, angle, rpm, next.ramp, next.q, applied, next.sum,
              current.state.integral_d, current.state.integral_q, current.v_alpha,
              current.v_beta, true, current.saturated, updated)
    return merge(next, (current=current.state,)), status
end

end
