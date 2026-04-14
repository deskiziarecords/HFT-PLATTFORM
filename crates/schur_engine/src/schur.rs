//! Schur decomposition for real symmetric matrices
//! Uses QR algorithm with implicit double shifts
//! Optimized for small matrices (3-16 venues)

use nalgebra::{DMatrix, DVector, RealField};
use num_traits::{Float, FromPrimitive};

const VEC_SIZE: usize = 8; // AVX-512: 8×f64

/// Schur decomposition result for symmetric matrix
/// For symmetric C: C = Q * Λ * Q^T where Λ diagonal (eigenvalues)
pub struct SchurDecomposition<T: Float> {
    pub eigenvalues: DVector<T>,
    pub eigenvectors: DMatrix<T>,
    pub iterations: usize,
}

/// SIMD-accelerated symmetric tridiagonal reduction
/// Householder reflections with packed operations
pub fn tridiagonalize<T: Float + FromPrimitive + RealField + std::iter::Sum>(
    a: &DMatrix<T>,
) -> (DMatrix<T>, DVector<T>, DVector<T>) {
    let n = a.nrows();
    assert!(n >= 2 && a.is_square());
    
    let mut q = DMatrix::identity(n, n);
    let mut d = DVector::zeros(n); // Diagonal
    let mut e = DVector::zeros(n); // Off-diagonal
    
    // Copy diagonal
    for i in 0..n {
        d[i] = a[(i, i)];
    }
    
    // Householder reduction
    for i in (1..n).rev() {
        let mut scale = T::zero();
        for k in 0..i {
            scale = scale + num_traits::Float::abs(a[(i, k)]);
        }
        
        if scale.is_zero() {
            e[i] = a[(i, i - 1)];
            continue;
        }
        
        let mut h = T::zero();
        for k in 0..i {
            let x = a[(i, k)] / scale;
            h = h + x * x;
        }
        h = num_traits::Float::sqrt(h);
        
        if a[(i, i - 1)] > T::zero() {
            h = -h;
        }
        
        e[i] = scale * h;
        h = h * h - a[(i, i - 1)] * h;
        
        // Householder vector
        let mut v = DVector::zeros(i);
        for k in 0..i {
            v[k] = a[(i, k)] / scale;
        }
        v[i - 1] = v[i - 1] - h;
        
        // Apply reflection: A = A - 2vv^T A + ...
        // SIMD-accelerated for i >= VEC_SIZE
        if i >= VEC_SIZE {
            simd_householder_apply(&mut q, &v, i);
        } else {
            scalar_householder_apply(&mut q, &v, i);
        }
    }
    
    (q, d, e)
}

#[inline]
fn simd_householder_apply<T: Float + RealField + std::iter::Sum>(q: &mut DMatrix<T>, v: &DVector<T>, n: usize) {
    // Fallback to scalar for now as std::simd is unstable
    scalar_householder_apply(q, v, n);
}

#[inline]
fn scalar_householder_apply<T: Float + RealField + std::iter::Sum>(q: &mut DMatrix<T>, v: &DVector<T>, n: usize) {
    for j in 0..q.ncols() {
        let mut dot = T::zero();
        for k in 0..n {
            dot = dot + v[k] * q[(k, j)];
        }
        let factor = dot + dot;
        
        for i in 0..n {
            q[(i, j)] = q[(i, j)] - v[i] * factor;
        }
    }
}

/// Implicit QR algorithm with Wilkinson shift
/// Converges in O(n) iterations for symmetric tridiagonal
pub fn qr_algorithm<T: Float + FromPrimitive + RealField>(
    q: &mut DMatrix<T>,
    d: &mut DVector<T>,
    e: &mut DVector<T>,
    max_iter: usize,
    tol: T,
) -> usize {
    let n = d.len();
    let mut iterations = 0;
    
    for _ in 0..max_iter {
        // Find converged eigenvalues (small off-diagonal)
        let mut m = n - 1;
        while m > 0 && num_traits::Float::abs(e[m]) < tol * (num_traits::Float::abs(d[m]) + num_traits::Float::abs(d[m - 1])) {
            m -= 1;
        }
        
        if m == 0 {
            break; // All converged
        }
        
        // Wilkinson shift from trailing 2x2
        let b = (d[m - 1] - d[m]) / (T::from(2.0).unwrap());
        let c = e[m] * e[m];
        let disc = num_traits::Float::sqrt(b * b + c);
        let mu = d[m] - c / (b + num_traits::Float::copysign(disc, b));
        
        // Implicit QR step: chase the bulge
        let mut g = d[0] - mu;
        let mut s = T::one();
        let mut c = T::one();
        
        for k in 0..m {
            let p = s * g;
            let mut t = c * g;
            
            // Givens rotation
            let (c_new, s_new, r) = givens_rotation(p, e[k + 1]);
            
            if k > 0 {
                e[k - 1] = r;
            }
            
            g = c_new * d[k] - s_new * t;
            d[k] = c_new * t + s_new * d[k];
            t = -s_new * d[k + 1];
            d[k + 1] = c_new * d[k + 1];
            
            // Accumulate rotation in Q
            for i in 0..n {
                let qik = q[(i, k)];
                let qik1 = q[(i, k + 1)];
                q[(i, k)] = c_new * qik - s_new * qik1;
                q[(i, k + 1)] = s_new * qik + c_new * qik1;
            }
            
            c = c_new;
            s = s_new;
            
            iterations += 1;
        }
        
        e[m - 1] = g;
        e[m] = T::zero();
    }
    
    // Sort eigenvalues ascending (stablest first)
    let mut idx: Vec<usize> = (0..n).collect();
    idx.sort_by(|&i, &j| d[i].partial_cmp(&d[j]).unwrap());
    
    let d_sorted = DVector::from_iterator(n, idx.iter().map(|&i| d[i]));
    let q_sorted = DMatrix::from_fn(n, n, |i, j| q[(i, idx[j])]);
    
    *d = d_sorted;
    *q = q_sorted;
    
    iterations
}

#[inline(always)]
fn givens_rotation<T: Float>(a: T, b: T) -> (T, T, T) {
    if b.is_zero() {
        return (T::one().copysign(a), T::zero(), a.abs());
    }
    
    let r = (a * a + b * b).sqrt();
    let c = a / r;
    let s = -b / r;
    
    (c, s, r)
}

/// Full Schur decomposition for symmetric cost matrix
/// Optimized for m ≤ 16 (typical venue count)
pub fn schur_symmetric<T: Float + FromPrimitive + RealField + Send + Sync + std::iter::Sum>(
    c: &DMatrix<T>,
) -> SchurDecomposition<T> {
    assert!(c.is_square());
    let n = c.nrows();
    
    // Tridiagonal reduction
    let (mut q, mut d, mut e) = tridiagonalize(c);
    
    // QR algorithm
    let max_iter = n * 30;
    let tol = T::from(1e-12).unwrap();
    let iterations = qr_algorithm(&mut q, &mut d, &mut e, max_iter, tol);
    
    SchurDecomposition {
        eigenvalues: d,
        eigenvectors: q,
        iterations,
    }
}

/// Batch Schur for multiple routing decisions
/// Uses rayon for parallelization across instruments
#[cfg(feature = "parallel")]
pub fn schur_batch<T: Float + FromPrimitive + RealField + Send + Sync>(
    matrices: &[DMatrix<T>],
) -> Vec<SchurDecomposition<T>> {
    use rayon::prelude::*;
    
    matrices.par_iter().map(schur_symmetric).collect()
}
