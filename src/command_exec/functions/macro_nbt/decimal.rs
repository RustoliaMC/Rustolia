//! DecimalFormat and the Java primitive string representations used in SNBT.
//!
//! DecimalFormat still uses the legacy binary-to-decimal digit selection.
//! Primitive toString uses the closest shortest round-tripping decimal.

use std::{cmp::Ordering, fmt::LowerExp};

const FRACTION_MASK: u64 = (1 << 52) - 1;

pub(super) fn format(value: f64) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-∞"
        } else {
            "∞"
        }
        .into();
    }

    let mut output = String::new();
    if value.is_sign_negative() {
        output.push('-');
    }
    if value == 0.0 {
        output.push('0');
        return output;
    }
    let mut decimal = legacy_digits(value.abs());
    decimal.round_fraction(15);
    decimal.write_fixed(&mut output);
    if output.starts_with("0.") {
        output.remove(0);
    }
    if output.starts_with("-0.") {
        output.remove(1);
    }
    output
}

struct Decimal {
    digits: Vec<u8>,
    /// Insertion point of the decimal separator, relative to the first digit.
    point: i32,
    rounded_up: bool,
    exact: bool,
}

impl Decimal {
    fn strip_trailing_zeroes(&mut self) {
        while self.digits.len() > 1 && self.digits.last() == Some(&0) {
            self.digits.pop();
        }
    }

    fn increment(&mut self) -> bool {
        for digit in self.digits.iter_mut().rev() {
            if *digit < 9 {
                *digit += 1;
                return false;
            }
            *digit = 0;
        }
        if self.digits.is_empty() {
            self.digits.push(1);
        } else {
            self.digits[0] = 1;
        }
        self.point += 1;
        true
    }

    fn round_fraction(&mut self, places: i32) {
        let keep = self.point + places;
        if keep < 0 {
            self.digits.clear();
            return;
        }
        // DigitList treats the underflow boundary before clearing trailing zeroes.
        if keep != 0 {
            self.strip_trailing_zeroes();
        }
        let keep = keep as usize;
        if keep >= self.digits.len() {
            return;
        }
        let round = match self.digits[keep] {
            6.. => true,
            5 if keep + 1 < self.digits.len() => self.digits[keep + 1..].iter().any(|&d| d != 0),
            5 if self.exact => keep != 0 && !self.digits[keep - 1].is_multiple_of(2),
            5 => !self.rounded_up,
            _ => false,
        };
        self.digits.truncate(keep);
        if round {
            self.increment();
        }
        self.strip_trailing_zeroes();
    }

    fn write_fixed(&self, out: &mut String) {
        if self.digits.is_empty() {
            out.push('0');
            return;
        }
        if self.point <= 0 {
            out.push_str("0.");
            out.extend(std::iter::repeat_n('0', (-self.point) as usize));
            out.extend(self.digits.iter().map(|&digit| char::from(b'0' + digit)));
            return;
        }
        for position in 0..(self.point as usize).max(self.digits.len()) {
            if position == self.point as usize {
                out.push('.');
            }
            out.push(char::from(
                b'0' + self.digits.get(position).copied().unwrap_or(0),
            ));
        }
    }
}

struct Scaled {
    fraction: u64,
    numerator: (i32, i32),
    denominator: (i32, i32),
    margin: (i32, i32),
    decimal_exponent: i32,
}

fn legacy_digits(value: f64) -> Decimal {
    let bits = value.to_bits();
    let mut fraction = bits & FRACTION_MASK;
    let mut exponent = (bits >> 52) as i32;
    let significant_bits;
    if exponent == 0 {
        let high_bit = 63 - fraction.leading_zeros() as i32;
        significant_bits = high_bit + 1;
        let shift = 52 - high_bit;
        fraction <<= shift;
        exponent = 1 - shift;
    } else {
        fraction |= 1 << 52;
        significant_bits = 53;
    }
    exponent -= 1023;

    let tail = fraction.trailing_zeros();
    let fraction_bits = 53 - tail as i32;
    let tiny = (fraction_bits - exponent - 1).max(0);
    // The legacy integer fast path retains more digits than shortest-roundtrip
    // conversion for some large values.
    if tiny == 0 && exponent <= 62 {
        let mut integer = value as u64;
        let insignificant = exponent - significant_bits - 1;
        if insignificant > 1 {
            let unit = 10_u64.pow((1_u64 << insignificant).ilog10());
            if unit > 1 {
                integer = (integer / unit + u64::from(integer % unit >= unit / 2)) * unit;
            }
        }
        let text = integer.to_string();
        return Decimal {
            digits: text
                .trim_end_matches('0')
                .bytes()
                .map(|b| b - b'0')
                .collect(),
            point: text.len() as i32,
            rounded_up: false,
            exact: false,
        };
    }

    let normalized = f64::from_bits((1023 << 52) | (fraction & FRACTION_MASK));
    #[expect(
        clippy::approx_constant,
        reason = "Matches the literal in Java FloatingDecimal.estimateDecExp"
    )]
    const EXPONENT_SCALE: f64 = 0.301029995663981;
    let estimate =
        (normalized - 1.5) * 0.289529654 + 0.176091259 + f64::from(exponent) * EXPONENT_SCALE;
    let decimal_exponent = estimate.floor() as i32;
    let num5 = (-decimal_exponent).max(0);
    let den5 = decimal_exponent.max(0);
    let mut num2 = num5 + tiny + exponent - (fraction_bits - 1);
    let mut den2 = den5 + tiny;
    // FloatingDecimal uses the smaller spacing on both sides of powers of two.
    let mut margin2 = num5 + tiny + exponent - significant_bits - i32::from(fraction_bits == 1);
    let common = num2.min(den2).min(margin2);
    num2 -= common;
    den2 -= common;
    margin2 -= common;

    let scaled = Scaled {
        fraction: fraction >> tail,
        numerator: (num5, num2),
        denominator: (den5, den2),
        margin: (num5, margin2),
        decimal_exponent,
    };
    let bits5 = |power: i32| match power {
        0 => 0,
        1..=26 => 64 - 5_u64.pow(power as u32).leading_zeros() as i32,
        _ => 3 * power,
    };
    let numerator_bits = fraction_bits + num2 + bits5(num5);
    let ten_denominator_bits = den2 + 1 + bits5(den5 + 1);
    let max_bits = numerator_bits.max(ten_denominator_bits);
    if max_bits < 64 {
        scaled.small_digits(max_bits < 32)
    } else {
        scaled.large_digits()
    }
}

struct DigitStep {
    digit: u8,
    low: bool,
    high: bool,
}

impl Scaled {
    fn collect(
        &self,
        mut step: impl FnMut() -> DigitStep,
        finish: impl FnOnce() -> (Ordering, bool),
    ) -> Decimal {
        let mut exponent = self.decimal_exponent;
        let first = step();
        let mut digits = Vec::with_capacity(18);
        if first.digit == 0 && !first.high {
            exponent -= 1;
        } else {
            digits.push(first.digit);
        }
        let mut last = first;
        if !(-3..8).contains(&exponent) || (!last.low && !last.high) {
            loop {
                last = step();
                digits.push(last.digit);
                if last.low || last.high {
                    break;
                }
            }
        }
        let (distance, exact) = finish();
        let round = last.high
            && (!last.low
                || distance.is_gt()
                || (distance.is_eq() && digits.last().is_some_and(|d| d % 2 != 0)));
        let mut decimal = Decimal {
            digits,
            point: exponent + 1,
            rounded_up: false,
            exact,
        };
        if round {
            decimal.rounded_up = !decimal.increment();
        }
        decimal
    }

    fn small_digits(&self, int: bool) -> Decimal {
        use std::cell::Cell;
        let scale = |seed, (pow5, pow2): (i32, i32)| (seed * 5_i64.pow(pow5 as u32)) << pow2;
        let denominator = scale(1, self.denominator);
        let ten_denominator = denominator * 10;
        let numerator = Cell::new(scale(self.fraction as i64, self.numerator));
        let mut margin = scale(1, self.margin);
        let wrap = |value: i64| if int { i64::from(value as i32) } else { value };
        let mut first = true;
        self.collect(
            || {
                let value = numerator.get();
                let digit = (value / denominator) as u8;
                let remainder = value % denominator * 10;
                numerator.set(remainder);
                margin = wrap(margin.wrapping_mul(10));
                let overflow = !first && margin <= 0;
                first = false;
                DigitStep {
                    digit,
                    low: overflow || remainder < margin,
                    high: overflow || wrap(remainder.wrapping_add(margin)) > ten_denominator,
                }
            },
            || {
                let remainder = numerator.get();
                (
                    wrap(remainder.wrapping_mul(2).wrapping_sub(ten_denominator)).cmp(&0),
                    remainder == 0,
                )
            },
        )
    }

    fn large_digits(&self) -> Decimal {
        use std::cell::RefCell;
        let scale = |seed, (pow5, pow2): (i32, i32)| Big::scaled(seed, pow5, pow2);
        let numerator = RefCell::new(scale(self.fraction, self.numerator));
        let denominator = scale(1, self.denominator);
        let mut ten_denominator = denominator.clone();
        ten_denominator.multiply(10);
        let mut margin = scale(1, self.margin);
        self.collect(
            || {
                let mut numerator = numerator.borrow_mut();
                let mut digit = 0;
                while *numerator >= denominator {
                    numerator.subtract(&denominator);
                    digit += 1;
                }
                numerator.multiply(10);
                margin.multiply(10);
                let low = *numerator < margin;
                let mut sum = numerator.clone();
                sum.add(&margin);
                DigitStep {
                    digit,
                    low,
                    high: sum >= ten_denominator,
                }
            },
            || {
                let mut remainder = numerator.borrow().clone();
                remainder.multiply(2);
                (remainder.cmp(&ten_denominator), remainder.0.is_empty())
            },
        )
    }
}

/// The large-number digit path only needs shifts, small products and sums.
/// Keep limbs least significant first, with no zero limbs at the high end.
#[derive(Clone, Eq, PartialEq)]
struct Big(Vec<u32>);

impl Ord for Big {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0
            .len()
            .cmp(&other.0.len())
            .then_with(|| self.0.iter().rev().cmp(other.0.iter().rev()))
    }
}

impl PartialOrd for Big {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Big {
    fn scaled(seed: u64, pow5: i32, pow2: i32) -> Self {
        let mut limbs = vec![0; pow2 as usize / 32];
        limbs.push(seed as u32);
        if seed >> 32 != 0 {
            limbs.push((seed >> 32) as u32);
        }
        let mut result = Self(limbs);
        result.multiply(1 << (pow2 % 32));
        for _ in 0..pow5 {
            result.multiply(5);
        }
        result
    }

    fn multiply(&mut self, factor: u32) {
        let mut carry = 0;
        for limb in &mut self.0 {
            let result = u64::from(*limb) * u64::from(factor) + carry;
            *limb = result as u32;
            carry = result >> 32;
        }
        if carry != 0 {
            self.0.push(carry as u32);
        }
    }

    fn add(&mut self, other: &Self) {
        self.0.resize(self.0.len().max(other.0.len()), 0);
        let mut carry = 0;
        for (i, limb) in self.0.iter_mut().enumerate() {
            let sum = u64::from(*limb) + u64::from(other.0.get(i).copied().unwrap_or(0)) + carry;
            *limb = sum as u32;
            carry = sum >> 32;
        }
        if carry != 0 {
            self.0.push(carry as u32);
        }
    }

    fn subtract(&mut self, other: &Self) {
        let mut borrow = 0;
        for (i, limb) in self.0.iter_mut().enumerate() {
            let difference =
                i64::from(*limb) - i64::from(other.0.get(i).copied().unwrap_or(0)) - borrow;
            *limb = difference as u32;
            borrow = i64::from(difference < 0);
        }
        while self.0.last() == Some(&0) {
            self.0.pop();
        }
    }
}

pub(crate) fn java_float(value: f32) -> String {
    java_primitive(f64::from(value), 9, |candidate| {
        candidate.parse::<f32>() == Ok(value.abs())
    })
}

pub(crate) fn java_double(value: f64) -> String {
    java_primitive(value, 17, |candidate| {
        candidate.parse::<f64>() == Ok(value.abs())
    })
}

fn java_primitive(value: f64, max_digits: usize, round_trips: impl Fn(&str) -> bool) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }
        .into();
    }
    let mut output = String::new();
    if value.is_sign_negative() {
        output.push('-');
    }
    if value == 0.0 {
        output.push_str("0.0");
        return output;
    }
    let (digits, exponent) = shortest(value.abs(), max_digits, round_trips);
    let mut decimal = Decimal {
        digits,
        point: exponent + 1,
        rounded_up: false,
        exact: false,
    };
    decimal.strip_trailing_zeroes();
    if (-3..7).contains(&exponent) {
        decimal.write_fixed(&mut output);
        if !output.contains('.') {
            output.push_str(".0");
        }
    } else {
        output.push(char::from(b'0' + decimal.digits[0]));
        output.push('.');
        if decimal.digits.len() == 1 {
            output.push('0');
        }
        output.extend(
            decimal.digits[1..]
                .iter()
                .map(|&digit| char::from(b'0' + digit)),
        );
        output.push('E');
        output.push_str(&exponent.to_string());
    }
    output
}

fn shortest(
    value: impl LowerExp + Copy,
    max_digits: usize,
    round_trips: impl Fn(&str) -> bool,
) -> (Vec<u8>, i32) {
    // At one significant digit Java also considers the nearest two-digit value.
    for precision in 1..max_digits {
        let text = format!("{value:.precision$e}");
        let (mantissa, exponent) = text.split_once('e').expect("scientific notation");
        let exponent: i32 = exponent.parse().expect("scientific exponent");
        let digits: Vec<_> = mantissa
            .bytes()
            .filter(u8::is_ascii_digit)
            .map(|b| b - b'0')
            .collect();
        if round_trips(&text) {
            return (digits, exponent);
        }
        // At a power-of-two boundary, the nearest decimal can fall outside the
        // shorter half of the rounding interval while its neighbor fits.
        let coefficient = digits
            .iter()
            .fold(0u64, |acc, &digit| acc * 10 + u64::from(digit));
        let scale = exponent - precision as i32;
        for neighbor in [coefficient - 1, coefficient + 1] {
            if round_trips(&format!("{neighbor}e{scale}")) {
                let digits: Vec<_> = neighbor
                    .to_string()
                    .bytes()
                    .map(|digit| digit - b'0')
                    .collect();
                let exponent = scale + digits.len() as i32 - 1;
                return (digits, exponent);
            }
        }
    }
    unreachable!("maximum round-trip precision is sufficient")
}
