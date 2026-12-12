model FixedSpeedMotor
  constant Real pi = 3.141592653589793;
  parameter Integer pole_pairs = 4;
  parameter Real resistance(unit = "Ohm") = 0.4;
  parameter Real inductance(unit = "H") = 0.001;
  parameter Real magnet_flux(unit = "Wb") = 0.02;
  parameter Real inertia(unit = "kg.m2") = 5e-4;
  parameter Real friction(unit = "N.m.s/rad") = 3e-4;
  input Real initial_angle(unit = "rad") = 0.23;
  input Boolean free_shaft = false;
  input Boolean locked_shaft = false;
  input Real load_torque(unit = "N.m") = 0;
  input Real shaft_rpm;
  input Boolean enabled;
  input Real v_alpha(unit = "V");
  input Real v_beta(unit = "V");
  output Real i_a(unit = "A");
  output Real i_b(unit = "A");
  output Real i_d(unit = "A", start = 0, fixed = true);
  output Real i_q(unit = "A", start = 0, fixed = true);
  output Real angle_rad(unit = "rad");
  output Real speed_rpm;
  output Integer hall_code;
protected
  Real omega_e(unit = "rad/s");
  Real shaft_omega(unit = "rad/s", start = 0, fixed = true);
  Real angle_advance(unit = "rad", start = 0, fixed = true);
  Real opposing_torque(unit = "N.m");
  Real c;
  Real s;
  Real i_beta(unit = "A");
  Real v_d(unit = "V");
  Real v_q(unit = "V");
  Real angle_wrapped(unit = "rad");
equation
  speed_rpm = if free_shaft then shaft_omega * 60 / (2 * pi) else shaft_rpm;
  omega_e = 2 * pi * pole_pairs * speed_rpm / 60;
  der(angle_advance) = omega_e;
  angle_rad = initial_angle + angle_advance;
  // Smooth the resisting load through zero so it cannot move a stopped shaft.
  opposing_torque = load_torque * tanh(shaft_omega / 1.0);
  der(shaft_omega) = if free_shaft and not locked_shaft then
    (1.5 * pole_pairs * magnet_flux * i_q - friction * shaft_omega - opposing_torque) / inertia
    else 0;
  c = cos(angle_rad);
  s = sin(angle_rad);
  v_d = c * v_alpha + s * v_beta;
  v_q = -s * v_alpha + c * v_beta;

  // The disabled branch represents the initial open circuit at zero current.
  // Current decay after an inverter trip is outside this plant fixture.
  der(i_d) = if enabled then (v_d - resistance * i_d) / inductance + omega_e * i_q else 0;
  der(i_q) = if enabled then (v_q - resistance * i_q - omega_e * magnet_flux) / inductance - omega_e * i_d else 0;

  i_a = c * i_d - s * i_q;
  i_beta = s * i_d + c * i_q;
  i_b = (-i_a + sqrt(3.0) * i_beta) / 2;

  // Sample the ideal three-bit Hall output at each control tick.
  angle_wrapped = noEvent(mod(angle_rad, 2 * pi));
  hall_code = noEvent(if angle_wrapped < pi / 3 then 1
      elseif angle_wrapped < 2 * pi / 3 then 5
      elseif angle_wrapped < pi then 4
      elseif angle_wrapped < 4 * pi / 3 then 6
      elseif angle_wrapped < 5 * pi / 3 then 2 else 3);
  annotation(experiment(StartTime = 0, StopTime = 0.12, Interval = 0.0001));
end FixedSpeedMotor;
