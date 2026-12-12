function run_examples()
    A = [1.0 0.1; 0.0 1.0];
    b = [0.005; 0.1];
    x = [1.0; 0.5];
    next = state_space_step(A, b, x, 2.0);
    assert(all(abs(next - [1.06; 0.70]) <= 1e-12));
    fprintf('Next state = [%.2f; %.2f]\n', next(1), next(2));

    labels = {'nominal', 'hold', 'unwind'};
    inputs = [
        0.00  0.50  0.01  2.0  8.0  2.0
        0.25  1.00  0.10  2.0  8.0  1.0
        2.00 -0.25  0.10  2.0  8.0  1.0
    ];
    expected = [0.04 1.04; 0.25 1.00; 1.80 1.00];
    for k = 1:numel(labels)
        args = num2cell(inputs(k, :));
        [integral_next, output] = pi_step(args{:});
        assert(all(abs([integral_next, output] - expected(k, :)) <= 1e-12));
        fprintf('%s (integral, output) = (%.2f, %.2f)\n', ...
            labels{k}, integral_next, output);
    end
end
