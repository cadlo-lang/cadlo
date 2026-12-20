//! Fixed-point conversion, rounding, and saturating arithmetic.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Format {
    pub bits: u8,
    pub frac: u8,
}

impl Format {
    pub fn new(word: &str, frac: u32) -> Option<Self> {
        let bits = match word {
            "I16" => 16,
            "I32" => 32,
            "I64" => 64,
            _ => return None,
        };
        if frac > u32::from(bits) {
            return None;
        }
        Some(Self {
            bits,
            frac: frac as u8,
        })
    }

    pub fn min_raw(self) -> i64 {
        if self.bits == 64 {
            i64::MIN
        } else {
            -(1i64 << (self.bits - 1))
        }
    }

    pub fn max_raw(self) -> i64 {
        if self.bits == 64 {
            i64::MAX
        } else {
            (1i64 << (self.bits - 1)) - 1
        }
    }

    pub fn scale(self) -> f64 {
        (1u64 << self.frac) as f64
    }

    pub fn name(self) -> String {
        let word = match self.bits {
            16 => "I16",
            32 => "I32",
            _ => "I64",
        };
        format!("Fixed<{word}, {}>", self.frac)
    }

    pub fn rust_ty(self) -> &'static str {
        match self.bits {
            16 => "::core::primitive::i16",
            32 => "::core::primitive::i32",
            _ => "::core::primitive::i64",
        }
    }
}

pub fn from_f64(value: f64, format: Format) -> Result<(i64, f64), String> {
    if !value.is_finite() {
        return Err("fixed-point constant must be finite".into());
    }
    let scaled = value * format.scale();
    let raw = round_nearest(scaled);
    if raw < format.min_raw() as f64 || raw > format.max_raw() as f64 {
        return Err(format!(
            "constant {value} does not fit in {}",
            format.name()
        ));
    }
    let raw = raw as i64;
    let error = raw as f64 / format.scale() - value;
    Ok((raw, error))
}

pub fn to_f64(raw: i64, format: Format) -> f64 {
    raw as f64 / format.scale()
}

pub fn saturate(raw: i64, format: Format) -> i64 {
    raw.clamp(format.min_raw(), format.max_raw())
}

pub fn rescale(raw: i64, from: Format, to: Format) -> i64 {
    let shifted = if to.frac >= from.frac {
        let shift = to.frac - from.frac;
        match raw.checked_shl(u32::from(shift)) {
            Some(value) if shift < 63 || raw == 0 => value,
            _ => {
                if raw.is_negative() {
                    to.min_raw()
                } else {
                    to.max_raw()
                }
            }
        }
    } else {
        let shift = from.frac - to.frac;
        round_shift(raw, shift)
    };
    saturate(shifted, to)
}

pub fn add(left: i64, right: i64, format: Format) -> i64 {
    saturate(left.saturating_add(right), format)
}

pub fn sub(left: i64, right: i64, format: Format) -> i64 {
    saturate(left.saturating_sub(right), format)
}

pub fn neg(value: i64, format: Format) -> i64 {
    saturate(value.saturating_neg(), format)
}

pub fn abs(value: i64, format: Format) -> i64 {
    if value == format.min_raw() {
        format.max_raw()
    } else {
        value.abs()
    }
}

pub fn mul(
    left: i64,
    right: i64,
    left_fmt: Format,
    right_fmt: Format,
) -> Result<(i64, Format), String> {
    let bits = left_fmt.bits.saturating_add(right_fmt.bits);
    if bits > 64 {
        return Err(format!(
            "fixed-point product of {} and {} is wider than 64 bits",
            left_fmt.name(),
            right_fmt.name()
        ));
    }
    let format = Format {
        bits,
        frac: left_fmt.frac.saturating_add(right_fmt.frac),
    };
    let raw = left.saturating_mul(right);
    Ok((saturate(raw, format), format))
}

pub fn div(left: i64, right: i64, format: Format) -> i64 {
    if right == 0 {
        return if left.is_negative() {
            format.min_raw()
        } else {
            format.max_raw()
        };
    }
    let scaled = (left as i128) << format.frac;
    let raw = div_round(scaled, right as i128);
    saturate(raw as i64, format)
}

fn round_nearest(value: f64) -> f64 {
    if value >= 0.0 {
        (value + 0.5).floor()
    } else {
        (value - 0.5).ceil()
    }
}

fn round_shift(raw: i64, shift: u8) -> i64 {
    if shift == 0 {
        return raw;
    }
    let half = 1i64 << (shift - 1);
    if raw >= 0 {
        (raw + half) >> shift
    } else {
        -(((-raw) + half) >> shift)
    }
}

fn div_round(numer: i128, denom: i128) -> i128 {
    let (numer, denom) = if denom < 0 {
        (-numer, -denom)
    } else {
        (numer, denom)
    };
    if numer >= 0 {
        (numer + denom / 2) / denom
    } else {
        -(((-numer) + denom / 2) / denom)
    }
}
