struct State
    heating::Bool
end

struct Input
    temperature_c::Float64
    sensor_ok::Bool
end

function init()
    return State(false)
end

function step(previous::State, input::Input)
    if !input.sensor_ok
        heating = false
    elseif input.temperature_c <= 19.0
        heating = true
    elseif input.temperature_c >= 21.0
        heating = false
    else
        heating = previous.heating
    end
    return (State(heating), heating)
end

function replay(path)
    state = init()
    state.heating && error("init did not turn heating off")
    output = IOBuffer()
    println(output, "tick,heating,output")
    open(path) do file
        header = "tick,temperature_c,sensor_ok,expected_heating,expected_output"
        readline(file) == header || error("expected CSV header $header")
        eof(file) && error("trace has no samples")
        for (index, line) in enumerate(eachline(file))
            tick = index - 1
            fields = strip.(split(line, ','; keepempty=true))
            length(fields) == 5 || error("tick $tick: expected five columns")
            parse(Int, fields[1]) == tick || error("expected tick $tick")
            temperature = parse(Float64, fields[2])
            sensor_ok = parse(Bool, fields[3])
            sensor_ok && !isfinite(temperature) &&
                error("tick $tick: valid sensor samples require finite temperature_c")
            expected = (parse(Bool, fields[4]), parse(Bool, fields[5]))

            state, command = step(state, Input(temperature, sensor_ok))
            actual = (state.heating, command)
            actual == expected || error("tick $tick: expected $expected, got $actual")
            println(output, tick, ',', state.heating, ',', command)
        end
    end
    return String(take!(output))
end

if abspath(PROGRAM_FILE) == abspath(@__FILE__)
    length(ARGS) == 1 || error("Usage: julia reference.jl <thermal-trace.csv>")
    print(replay(ARGS[1]))
end
