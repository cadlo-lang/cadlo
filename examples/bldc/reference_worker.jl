include("reference.jl")
using .BldcReference: CurrentState, current_step, hall_step, initial_drive, drive_step

if ARGS == ["--drive"]
    let state = initial_drive()
        for line in eachline(stdin)
            fields = split(line, ',')
            length(fields) == 8 || error("Expected eight drive sample fields")
            tick, code = parse.(Int64, fields[1:2])
            start, reset, valid = parse.(Bool, fields[3:5])
            i_a, i_b, target = parse.(Float64, fields[6:8])
            state, status = drive_step(state, tick, code, start, reset, valid, i_a, i_b, target)
            println(join(status, ','))
            flush(stdout)
        end
    end
elseif ARGS == ["--hall"]
    for line in eachline(stdin)
        fields = split(line, ',')
        length(fields) == 7 || error("Expected seven Hall estimator fields")
        values = parse.(Int64, fields[1:6])
        next, angle, ready = hall_step(Tuple(values[1:4]), values[5], values[6], parse(Bool, fields[7]))
        println(join((next..., angle, ready), ','))
        flush(stdout)
    end
else
    for line in eachline(stdin)
        values = parse.(Float64, split(line, ','))
        length(values) == 8 || error("Expected eight current-loop values")
        all(isfinite, values) && values[8] > 0.0 || error("Invalid current-loop inputs")
        result = current_step(CurrentState(values[1], values[2]), values[3:7]...;
                              voltage_limit=values[8])
        output = (result.i_d, result.i_q, result.state.integral_d,
                  result.state.integral_q, result.v_alpha, result.v_beta, result.saturated)
        println(join(output, ','))
        flush(stdout)
    end
end
