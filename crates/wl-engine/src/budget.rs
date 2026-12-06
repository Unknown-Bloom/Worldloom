//! 预算与骰子。
//!
//! 随机结果必须在调用 LLM 之前确定（PLAN §3），所以这里用确定性 LCG，
//! 同一个 (seed, chapter, check) 永远得到同一个结果——方便复现与对拍。

pub struct Budget {
    pub limit_cny: f64,
    pub spent_cny: f64,
}

impl Budget {
    pub fn new(limit_cny: f64) -> Self {
        Self {
            limit_cny,
            spent_cny: 0.0,
        }
    }

    /// 上限 <= 0 视为不限（本地模型场景）。
    pub fn allows(&self) -> bool {
        self.limit_cny <= 0.0 || self.spent_cny < self.limit_cny
    }

    pub fn charge(&mut self, cost: f64) {
        if cost.is_finite() && cost > 0.0 {
            self.spent_cny += cost;
        }
    }

    pub fn remaining(&self) -> f64 {
        if self.limit_cny <= 0.0 {
            f64::INFINITY
        } else {
            (self.limit_cny - self.spent_cny).max(0.0)
        }
    }
}

/// 线性同余，够用且可复现。
pub fn roll(seed: u64, chapter: i32, check: &str) -> i32 {
    let mut h = seed ^ (chapter as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for b in check.as_bytes() {
        h = h.wrapping_mul(0x0100_0000_01B3).wrapping_add(*b as u64);
    }
    (h % 100 + 1) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dice_is_deterministic() {
        assert_eq!(
            roll(42, 3, "linzhao_reads_moyu"),
            roll(42, 3, "linzhao_reads_moyu")
        );
        assert_ne!(roll(42, 3, "a"), roll(42, 3, "b"));
    }

    #[test]
    fn budget_stops_at_limit() {
        let mut b = Budget::new(1.0);
        b.charge(0.6);
        assert!(b.allows());
        b.charge(0.5);
        assert!(!b.allows());
        assert_eq!(b.remaining(), 0.0);
    }
}
