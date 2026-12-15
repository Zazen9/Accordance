//! Elementwise functions written so the compiler can vectorise them.
//!
//! The network evaluates tens of thousands of sines and sigmoids per hop, so calling
//! the scalar standard library for each would dominate the run time.

/// `a * b + c`, fused where the target has the instruction. Elsewhere `f32::mul_add`
/// would be a library call, which is far slower than two instructions.
#[inline(always)]
pub fn fma(a: f32, b: f32, c: f32) -> f32 {
    if cfg!(any(target_arch = "aarch64", target_feature = "fma")) {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}

/// `e^x`, with `x` clamped to the range that gives a normal `f32`.
#[inline(always)]
fn exp(x: f32) -> f32 {
    // Adding this constant rounds to an integer, left in the low mantissa bits.
    const ROUND: f32 = 12_582_912.0;
    let x = x.clamp(-87.0, 88.0);
    let shifted = fma(x, std::f32::consts::LOG2_E, ROUND);
    let n = shifted - ROUND;
    let r = fma(n, -0.693_359_4, x);
    let r = fma(n, 2.121_944_4e-4, r);
    let mut p = 1.987_569_1e-4;
    p = fma(p, r, 1.398_199_9e-3);
    p = fma(p, r, 8.333_452e-3);
    p = fma(p, r, 4.166_579_6e-2);
    p = fma(p, r, 1.666_666_5e-1);
    p = fma(p, r, 0.5);
    p = fma(p, r, 1.0);
    p = fma(p, r, 1.0);
    let exponent = shifted.to_bits().wrapping_sub(ROUND.to_bits());
    p * f32::from_bits(exponent.wrapping_add(127) << 23)
}

#[inline(always)]
pub fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + exp(-x))
}

pub fn sigmoid_all(x: &mut [f32]) {
    x.iter_mut().for_each(|v| *v = sigmoid(*v));
}

/// SiLU, `x * sigmoid(x)`.
pub fn silu_all(x: &mut [f32]) {
    x.iter_mut().for_each(|v| *v *= sigmoid(*v));
}

pub fn tanh_all(x: &mut [f32]) {
    x.iter_mut()
        .for_each(|v| *v = 1.0 - 2.0 / (1.0 + exp(2.0 * *v)));
}

/// Writes `sin(2πx)` and `cos(2πx)` for each `x = scale * input`.
pub fn sin_cos_turns(scale: f32, input: &[f32], sin: &mut [f32], cos: &mut [f32]) {
    for ((&v, s), c) in input.iter().zip(sin).zip(cos) {
        let turns = scale * v;
        // Reduce to a quarter turn around zero; `half` is the number of half turns.
        const ROUND: f32 = 12_582_912.0;
        let shifted = fma(turns, 2.0, ROUND);
        let half = shifted - ROUND;
        let r = (turns - 0.5 * half) * std::f32::consts::TAU;
        let sign = shifted.to_bits() << 31;
        let r2 = r * r;
        let mut p = -2.505_210_8e-8;
        p = fma(p, r2, 2.755_731_9e-6);
        p = fma(p, r2, -1.984_127e-4);
        p = fma(p, r2, 8.333_333e-3);
        p = fma(p, r2, -1.666_666_7e-1);
        let sine = fma(p * r2, r, r);
        let mut q = 2.087_675_7e-9;
        q = fma(q, r2, -2.755_732e-7);
        q = fma(q, r2, 2.480_158_7e-5);
        q = fma(q, r2, -1.388_888_9e-3);
        q = fma(q, r2, 4.166_666_7e-2);
        q = fma(q, r2, -0.5);
        let cosine = fma(q, r2, 1.0);
        *s = f32::from_bits(sine.to_bits() ^ sign);
        *c = f32::from_bits(cosine.to_bits() ^ sign);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sweep(lo: f32, hi: f32) -> Vec<f32> {
        (0..=20_000)
            .map(|i| lo + (hi - lo) * i as f32 / 20_000.0)
            .collect()
    }

    #[test]
    fn exponentials_match_the_standard_library() {
        for x in sweep(-80.0, 80.0) {
            assert!((exp(x) / x.exp() - 1.0).abs() < 3e-7, "exp({x})");
        }
        for x in sweep(-200.0, 200.0) {
            let exact = 1.0 / (1.0 + (-f64::from(x)).exp());
            assert!((f64::from(sigmoid(x)) - exact).abs() < 2e-7, "sigmoid({x})");
            let mut t = [x];
            tanh_all(&mut t);
            assert!((t[0] - x.tanh()).abs() < 3e-7, "tanh({x})");
        }
    }

    #[test]
    fn sines_match_the_standard_library() {
        let x = sweep(-30.0, 30.0);
        let (mut sin, mut cos) = (vec![0.0; x.len()], vec![0.0; x.len()]);
        sin_cos_turns(3.7, &x, &mut sin, &mut cos);
        for ((x, s), c) in x.iter().zip(sin).zip(cos) {
            let (es, ec) = (f64::from(3.7 * x) * std::f64::consts::TAU).sin_cos();
            assert!((f64::from(s) - es).abs() < 1e-6, "sin at {x}: {s} {es}");
            assert!((f64::from(c) - ec).abs() < 1e-6, "cos at {x}: {c} {ec}");
        }
    }
}
