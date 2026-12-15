//! Composable callbacks for region command execution.

pub mod functionals;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NumericPair<A, B> {
    pub first: A,
    pub second: B,
}

impl<A, B> NumericPair<A, B> {
    pub fn map_first<C>(self, apply: impl FnOnce(A) -> C) -> NumericPair<C, B> {
        NumericPair {
            first: apply(self.first),
            second: self.second,
        }
    }

    pub fn map_second<C>(self, apply: impl FnOnce(B) -> C) -> NumericPair<A, C> {
        NumericPair {
            first: self.first,
            second: apply(self.second),
        }
    }

    pub fn map_both<C, D>(
        self,
        first: impl FnOnce(A) -> C,
        second: impl FnOnce(B) -> D,
    ) -> NumericPair<C, D> {
        self.map_first(first).map_second(second)
    }
}

pub struct ExecutionCallbacks;

impl ExecutionCallbacks {
    pub fn nothing<T>() -> impl Fn(T) -> T {
        std::convert::identity
    }

    pub fn map_pair_first<A, B, C>(
        apply: impl Fn(A) -> C,
    ) -> impl Fn(NumericPair<A, B>) -> NumericPair<C, B> {
        move |pair| pair.map_first(&apply)
    }

    pub fn map_pair_second<A, B, C>(
        apply: impl Fn(B) -> C,
    ) -> impl Fn(NumericPair<A, B>) -> NumericPair<A, C> {
        move |pair| pair.map_second(&apply)
    }

    pub fn map_pair_both<A, B, C, D>(
        first: impl Fn(A) -> C,
        second: impl Fn(B) -> D,
    ) -> impl Fn(NumericPair<A, B>) -> NumericPair<C, D> {
        move |pair| pair.map_both(&first, &second)
    }
}
impl ExecutionCallbacks {
    pub fn increment_int() -> impl Fn(i32) -> i32 {
        move |value: i32| value.wrapping_add(1)
    }

    pub fn decrement_int() -> impl Fn(i32) -> i32 {
        move |value: i32| value.wrapping_sub(1)
    }

    pub fn add_int(amount: i32) -> impl Fn(i32) -> i32 {
        move |value: i32| value.wrapping_add(amount)
    }

    pub fn subtract_int(amount: i32) -> impl Fn(i32) -> i32 {
        move |value: i32| value.wrapping_sub(amount)
    }

    pub fn multiply_int(amount: i32) -> impl Fn(i32) -> i32 {
        move |value: i32| value.wrapping_mul(amount)
    }

    pub fn divide_int(amount: i32) -> impl Fn(i32) -> functionals::CommandResult<i32> {
        move |value: i32| {
            if amount == 0 {
                Err(functionals::CommandSyntaxError {
                    message: "division by zero".into(),
                    cursor: None,
                })
            } else {
                Ok(value.wrapping_div(amount))
            }
        }
    }

    pub fn increment_long() -> impl Fn(i64) -> i64 {
        move |value: i64| value.wrapping_add(1)
    }

    pub fn decrement_long() -> impl Fn(i64) -> i64 {
        move |value: i64| value.wrapping_sub(1)
    }

    pub fn add_long(amount: i64) -> impl Fn(i64) -> i64 {
        move |value: i64| value.wrapping_add(amount)
    }

    pub fn subtract_long(amount: i64) -> impl Fn(i64) -> i64 {
        move |value: i64| value.wrapping_sub(amount)
    }

    pub fn multiply_long(amount: i64) -> impl Fn(i64) -> i64 {
        move |value: i64| value.wrapping_mul(amount)
    }

    pub fn divide_long(amount: i64) -> impl Fn(i64) -> functionals::CommandResult<i64> {
        move |value: i64| {
            if amount == 0 {
                Err(functionals::CommandSyntaxError {
                    message: "division by zero".into(),
                    cursor: None,
                })
            } else {
                Ok(value.wrapping_div(amount))
            }
        }
    }

    pub fn increment_float() -> impl Fn(f32) -> f32 {
        move |value: f32| value + 1.0
    }

    pub fn decrement_float() -> impl Fn(f32) -> f32 {
        move |value: f32| value - 1.0
    }

    pub fn add_float(amount: f32) -> impl Fn(f32) -> f32 {
        move |value: f32| value + amount
    }

    pub fn subtract_float(amount: f32) -> impl Fn(f32) -> f32 {
        move |value: f32| value - amount
    }

    pub fn multiply_float(amount: f32) -> impl Fn(f32) -> f32 {
        move |value: f32| value * amount
    }

    pub fn divide_float(amount: f32) -> impl Fn(f32) -> f32 {
        move |value: f32| value / amount
    }

    pub fn increment_double() -> impl Fn(f64) -> f64 {
        move |value: f64| value + 1.0
    }

    pub fn decrement_double() -> impl Fn(f64) -> f64 {
        move |value: f64| value - 1.0
    }

    pub fn add_double(amount: f64) -> impl Fn(f64) -> f64 {
        move |value: f64| value + amount
    }

    pub fn subtract_double(amount: f64) -> impl Fn(f64) -> f64 {
        move |value: f64| value - amount
    }

    pub fn multiply_double(amount: f64) -> impl Fn(f64) -> f64 {
        move |value: f64| value * amount
    }

    pub fn divide_double(amount: f64) -> impl Fn(f64) -> f64 {
        move |value: f64| value / amount
    }
}
