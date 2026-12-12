include("reference.jl")
using .BldcReference: CurrentState, current_step
using Test

const HEADER = "case,integral_d,integral_q,i_a,i_b,angle_rad,target_d,target_q,voltage_limit,i_d,i_q,next_integral_d,next_integral_q,v_alpha,v_beta,saturated"

open(joinpath(@__DIR__, "current_vectors.csv")) do file
    readline(file) == HEADER || error("Unexpected current-vector fixture header")
    @testset "BLDC current loop" begin
        for line in eachline(file)
            fields = split(line, ',')
            @testset "$(fields[1])" begin
                @test length(fields) == 16
                values = parse.(Float64, fields[2:15])
                integral_d, integral_q, i_a, i_b, angle, target_d, target_q, limit = values[1:8]
                result = current_step(CurrentState(integral_d, integral_q), i_a, i_b,
                                      angle, target_d, target_q; voltage_limit=limit)
                expected = values[9:14]
                actual = (result.i_d, result.i_q, result.state.integral_d,
                          result.state.integral_q, result.v_alpha, result.v_beta)
                for (value, wanted) in zip(actual, expected)
                    @test isapprox(value, wanted; atol=1e-12, rtol=0.0)
                end
                @test result.saturated == parse(Bool, fields[16])
            end
        end
    end
end
