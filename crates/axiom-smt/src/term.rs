//! Integer terms and Boolean goals for machine arithmetic. Keep the SMT-LIB
//! serialization of signed literals and ranges in one place.
use axiom_types::Integer;

#[derive(Clone, Copy)]
pub(super) struct Int<'a>(pub &'a str);
pub(super) struct Predicate(String);

impl Predicate {
    pub fn render(self) -> String {
        self.0
    }
    fn and(self, other: Self) -> Self {
        Self(format!("(and {} {})", self.0, other.0))
    }
}

pub(super) fn numeral(n: i128) -> String {
    if n < 0 {
        format!("(- {})", n.unsigned_abs())
    } else {
        n.to_string()
    }
}

impl Int<'_> {
    pub fn bounds(self, width: Integer) -> [Predicate; 2] {
        let (lo, hi) = width.bounds();
        [
            Predicate(format!("(>= {} {})", self.0, numeral(lo))),
            Predicate(format!("(<= {} {hi})", self.0)),
        ]
    }
    pub fn fits(self, width: Integer) -> Predicate {
        let [lo, hi] = self.bounds(width);
        lo.and(hi)
    }
    pub fn negatable(self) -> Predicate {
        Predicate(format!("(not (= {} {}))", self.0, numeral(i64::MIN.into())))
    }
    pub fn nonzero(self) -> Predicate {
        Predicate(format!("(not (= {} 0))", self.0))
    }
    pub fn signed_division_fits(self, rhs: Int<'_>) -> Predicate {
        Predicate(format!(
            "(not (and (= {} {}) (= {} (- 1))))",
            self.0,
            numeral(i64::MIN.into()),
            rhs.0
        ))
    }
}
