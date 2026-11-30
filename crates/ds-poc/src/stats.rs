/// A batch of measurements (e.g. one second's worth of latencies).
#[derive(Default, Clone)]
pub struct Series(Vec<f64>);

impl Series {
    pub fn push(&mut self, v: f64) {
        self.0.push(v);
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn avg(&self) -> f64 {
        if self.0.is_empty() {
            0.0
        } else {
            self.0.iter().sum::<f64>() / self.0.len() as f64
        }
    }

    pub fn percentile(&self, p: f64) -> f64 {
        if self.0.is_empty() {
            return 0.0;
        }
        let mut v = self.0.clone();
        v.sort_by(f64::total_cmp);
        v[((v.len() - 1) as f64 * p).round() as usize]
    }

    pub fn extend(&mut self, other: &Series) {
        self.0.extend_from_slice(&other.0);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avg_and_percentile() {
        let mut s = Series::default();
        for v in 1..=100 {
            s.push(v as f64);
        }
        assert_eq!(s.avg(), 50.5);
        assert_eq!(s.percentile(0.95), 95.0);
        assert_eq!(Series::default().avg(), 0.0);
    }
}
