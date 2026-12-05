//! Kleine deterministische Ausgleichung ohne zusätzliche Abhängigkeit.
pub(crate) fn loesen<const N: usize>(mut a: [[f64; N]; N], mut b: [f64; N]) -> Option<[f64; N]> {
    for k in 0..N {
        let pivot = (k..N).max_by(|&i, &j| a[i][k].abs().total_cmp(&a[j][k].abs()))?;
        if a[pivot][k].abs() < 1e-14 {
            return None;
        }
        a.swap(k, pivot);
        b.swap(k, pivot);
        let d = a[k][k];
        for v in &mut a[k][k..] {
            *v /= d;
        }
        b[k] /= d;
        for i in 0..N {
            if i == k {
                continue;
            }
            let f = a[i][k];
            let pivot_row = a[k];
            for (v, pivot) in a[i][k..].iter_mut().zip(&pivot_row[k..]) {
                *v -= f * pivot;
            }
            b[i] -= f * b[k];
        }
    }
    b.iter().all(|v| v.is_finite()).then_some(b)
}
pub(crate) fn normal<const N: usize>(a: &mut [[f64; N]; N], b: &mut [f64; N], j: [f64; N], r: f64) {
    for x in 0..N {
        b[x] += j[x] * r;
        for y in 0..N {
            a[x][y] += j[x] * j[y];
        }
    }
}
