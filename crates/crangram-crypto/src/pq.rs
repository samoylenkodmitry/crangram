//! Pollard's rho (Brent variant) factorization for MTProto `pq` proof-of-work.

use crate::CryptoError;

const SMALL_PRIMES: [u64; 15] = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47];
const MILLER_RABIN_U64_BASES: [u64; 7] = [2, 325, 9375, 28178, 450_775, 9_780_504, 1_795_265_022];
const BRENT_SEEDS: [(u64, u64); 8] = [
    (1, 2),
    (3, 7),
    (5, 11),
    (7, 13),
    (11, 17),
    (13, 23),
    (17, 29),
    (19, 31),
];
const MAX_BATCH: u64 = 128;

/// Factorizes `pq` into `(p, q)` such that `p < q` and `p * q == pq`.
///
/// Uses trial division for small factors and deterministic Pollard's rho with Brent's cycle
/// detection in `u128` modular arithmetic.
pub fn factorize_pq(pq: u64) -> Result<(u64, u64), CryptoError> {
    if pq < 6 || is_prime_u64(pq) {
        return Err(CryptoError::FactorizationFailed);
    }
    for prime in SMALL_PRIMES {
        if pq.is_multiple_of(prime) {
            return ordered_pair(prime, pq / prime);
        }
    }
    for (c, y0) in BRENT_SEEDS {
        if let Some(factor) = pollard_brent(pq, c, y0) {
            return ordered_pair(factor, pq / factor);
        }
    }
    Err(CryptoError::FactorizationFailed)
}

fn ordered_pair(a: u64, b: u64) -> Result<(u64, u64), CryptoError> {
    if a == b || a <= 1 || b <= 1 {
        return Err(CryptoError::FactorizationFailed);
    }
    Ok(if a < b { (a, b) } else { (b, a) })
}

fn pollard_brent(n: u64, c: u64, y0: u64) -> Option<u64> {
    let c = c % n;
    let mut y = y0 % n;
    let mut r = 1u64;
    let mut q = 1u64;
    let mut g = 1u64;
    let mut ys = y;
    let mut x = y;

    while g == 1 {
        x = y;
        for _ in 0..r {
            y = step(y, c, n);
        }
        let mut k = 0u64;
        while k < r && g == 1 {
            ys = y;
            let limit = MAX_BATCH.min(r - k);
            for _ in 0..limit {
                y = step(y, c, n);
                let diff = x.abs_diff(y);
                q = mul_mod(q, diff, n);
            }
            g = gcd(q, n);
            k += limit;
        }
        r = r.saturating_mul(2);
    }

    if g == n {
        loop {
            ys = step(ys, c, n);
            g = gcd(x.abs_diff(ys), n);
            if g > 1 {
                break;
            }
        }
    }

    if g > 1 && g < n { Some(g) } else { None }
}

fn step(x: u64, c: u64, n: u64) -> u64 {
    let sq = mul_mod(x, x, n);
    let sum = u128::from(sq) + u128::from(c);
    (sum % u128::from(n)) as u64
}

fn mul_mod(a: u64, b: u64, m: u64) -> u64 {
    ((u128::from(a) * u128::from(b)) % u128::from(m)) as u64
}

fn pow_mod(mut base: u64, mut exp: u64, modulus: u64) -> u64 {
    let mut acc = 1u64;
    base %= modulus;
    while exp > 0 {
        if exp & 1 == 1 {
            acc = mul_mod(acc, base, modulus);
        }
        base = mul_mod(base, base, modulus);
        exp >>= 1;
    }
    acc
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

fn is_prime_u64(n: u64) -> bool {
    if n < 2 {
        return false;
    }
    for prime in SMALL_PRIMES {
        if n == prime {
            return true;
        }
        if n.is_multiple_of(prime) {
            return false;
        }
    }
    let d = (n - 1) >> (n - 1).trailing_zeros();
    let s = (n - 1).trailing_zeros();
    for base in MILLER_RABIN_U64_BASES {
        let a = base % n;
        if a == 0 {
            continue;
        }
        let mut x = pow_mod(a, d, n);
        if x == 1 || x == n - 1 {
            continue;
        }
        let mut witness = true;
        for _ in 1..s {
            x = mul_mod(x, x, n);
            if x == n - 1 {
                witness = false;
                break;
            }
        }
        if witness {
            return false;
        }
    }
    true
}
