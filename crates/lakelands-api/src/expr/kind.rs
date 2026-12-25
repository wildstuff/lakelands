//! The kind of value an expression certainly computes, whatever record it
//! is evaluated over, read off the evaluator's own rules (`lakelands-core`, `expr::eval`):
//! a literal, a function's result, arithmetic over certain kinds, a field
//! by its declared kind. A text is never certain to fail, since one that
//! reads as a number or an instant is one; where the kind depends on the
//! record (a `json` field, two kinds under `if`, a setting) nothing is said.
//! A path that steps into a field that holds no members can never read.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::{ArithOp, Expr, Func, Literal};
use crate::FieldName;
use crate::error::Case;
use crate::ontology::StorageKind;

/// What an expression certainly computes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// True or false.
    Boolean,
    /// An exact number.
    Number,
    /// Text.
    Text,
    /// An instant.
    Instant,
    /// A duration.
    Duration,
}

impl Kind {
    /// The kind, for a person.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Boolean => "a boolean",
            Kind::Number => "a number",
            Kind::Text => "a text",
            Kind::Instant => "an instant",
            Kind::Duration => "a duration",
        }
    }

    /// The kind a field of kind `field` is read as; `None` where it is
    /// none of them.
    pub fn read(field: StorageKind) -> Option<Kind> {
        use StorageKind as S;
        match field {
            S::Number | S::Decimal => Some(Kind::Number),
            S::Boolean => Some(Kind::Boolean),
            S::DateTime | S::Date => Some(Kind::Instant),
            S::Text | S::Reference => Some(Kind::Text),
            _ => None,
        }
    }

    /// Whether a value of this kind can land in a field of kind `field`,
    /// as the fold lands one (`eval::to_json` in `lakelands-core`).
    pub fn lands(self, field: StorageKind) -> bool {
        use StorageKind as S;
        match field {
            S::Text | S::Reference | S::Json => true,
            S::Number | S::Decimal => matches!(self, Kind::Number | Kind::Text),
            S::Boolean => self == Kind::Boolean,
            S::DateTime | S::Date => matches!(self, Kind::Instant | Kind::Text),
            S::Bytes | S::Vector | S::Geo => false,
        }
    }
}

/// The kind, for a person: "a number".
impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// What a path reads: the declared kind of the last field it reaches and
/// how many of its segments reach it, one, or more where the path steps
/// through references.
pub type Reads<'a> = &'a dyn Fn(&[FieldName]) -> Option<(StorageKind, usize)>;

/// The kind `e` certainly computes, `None` where that depends on the
/// record; or why it can never be evaluated. `field` answers what each
/// path reads.
pub fn of(e: &Expr, field: Reads<'_>) -> Result<Option<Kind>, Case> {
    use Kind::{Boolean, Duration, Instant, Number, Text};
    let expr = || super::print(e);
    Ok(match e {
        Expr::Lit { value } => match value {
            Literal::Null => None,
            Literal::Bool(_) => Some(Boolean),
            Literal::Number(_) => Some(Number),
            Literal::Text(_) => Some(Text),
            Literal::Duration(_) => Some(Duration),
        },
        Expr::Path { path } => match field(path) {
            Some((k, n)) if n == path.len() => Kind::read(k),
            // A longer path walks into a `json` or `geo` value's members;
            // into anything else it reads nothing, whatever the record
            // holds. `payload.<name>` is a call's payload.
            Some((k, n))
                if !matches!(k, StorageKind::Json | StorageKind::Geo)
                    && path[0].as_str() != "payload" =>
            {
                let (expr, field) = (expr(), path[n - 1].clone());
                return Err(match k {
                    StorageKind::Reference => Case::StepsIntoReference { expr, field },
                    _ => Case::StepsIntoScalar { expr, field },
                });
            }
            _ => None,
        },
        Expr::Cmp { lhs, rhs, .. } => of(lhs, field).and(of(rhs, field)).map(|_| Some(Boolean))?,
        Expr::In { arg, list: args } => {
            (std::iter::once(&**arg).chain(args)).try_for_each(|c| of(c, field).map(|_| ()))?;
            Some(Boolean)
        }
        Expr::And { args } | Expr::Or { args } => {
            args.iter().try_for_each(|c| of(c, field).map(|_| ()))?;
            Some(Boolean)
        }
        Expr::Not { arg } | Expr::IsNull { arg } => of(arg, field).map(|_| Some(Boolean))?,
        Expr::Neg { arg } => match of(arg, field)? {
            Some(k @ (Number | Duration)) => Some(k),
            Some(kind @ (Boolean | Instant)) => {
                return Err(Case::KindNegates { expr: expr(), kind });
            }
            _ => None,
        },
        Expr::Arith { arith, lhs, rhs } => match (of(lhs, field)?, of(rhs, field)?) {
            // A text may read as a number or an instant; so may what is
            // not known.
            (None | Some(Text), _) | (_, None | Some(Text)) => None,
            (Some(l), Some(r)) => Some(match (arith, l, r) {
                (_, Number, Number) => Number,
                (ArithOp::Sub, Instant, Instant) => Duration,
                (ArithOp::Add | ArithOp::Sub, Instant, Duration) => Instant,
                (ArithOp::Add, Duration, Instant) => Instant,
                (ArithOp::Add | ArithOp::Sub, Duration, Duration) => Duration,
                (ArithOp::Div, Duration, Duration) => Number,
                (ArithOp::Mul | ArithOp::Div, Duration, Number) => Duration,
                (ArithOp::Mul, Number, Duration) => Duration,
                (_, left, right) => {
                    return Err(Case::KindSides {
                        expr: expr(),
                        left,
                        right,
                    });
                }
            }),
        },
        // What another type's field holds is not known here.
        Expr::Call {
            func: Func::InForce,
            ..
        } => None,
        Expr::Call { func, args } => {
            let kinds: Vec<Option<Kind>> =
                (args.iter().map(|a| of(a, field))).collect::<Result<_, _>>()?;
            let first = kinds.first().copied().flatten();
            match func {
                Func::Now | Func::Today | Func::KnownAt | Func::SeenAt | Func::DateBucket => {
                    Some(Instant)
                }
                Func::Changed | Func::Retired | Func::Created => Some(Boolean),
                Func::Contains | Func::StartsWith => Some(Boolean),
                Func::InSet | Func::Exists => Some(Boolean),
                Func::Matches => Some(Boolean),
                // Text or null, and which one depends on the record.
                Func::Extract => None,
                Func::Lower | Func::Upper | Func::Trim | Func::Concat | Func::Substr => Some(Text),
                Func::Replace => Some(Text),
                Func::Len | Func::Count => Some(Number),
                Func::AddMonths | Func::EndOf => match (func, kinds.get(1).copied().flatten()) {
                    (Func::AddMonths, Some(kind @ (Boolean | Instant | Duration))) => {
                        return Err(Case::KindTakesNumber { expr: expr(), kind });
                    }
                    _ => Some(Instant),
                },
                Func::Abs | Func::Round | Func::Floor | Func::Sum | Func::Avg => match first {
                    Some(kind @ (Boolean | Instant | Duration)) => {
                        return Err(Case::KindTakesNumber { expr: expr(), kind });
                    }
                    _ => Some(Number),
                },
                Func::Previous
                | Func::Preceding
                | Func::Highest
                | Func::Lowest
                | Func::InForce
                | Func::Min
                | Func::Max
                | Func::First
                | Func::Last => first,
                Func::If => kinds
                    .get(1)
                    .copied()
                    .flatten()
                    .filter(|k| kinds.get(2) == Some(&Some(*k))),
                Func::Coalesce => first.filter(|k| kinds.iter().all(|x| x == &Some(*k))),
                // A setting's value on a day: `at`, where given, is a date
                // or an instant (090).
                Func::Setting => match kinds.get(1).copied().flatten() {
                    Some(kind @ (Boolean | Number | Duration)) => {
                        return Err(Case::KindTakesDate { expr: expr(), kind });
                    }
                    _ => None,
                },
                Func::Param => None,
            }
        }
    })
}

/// Why a comparison of `e` can never hold: one side is a field declared
/// `text`, the other certainly a number, an instant, a duration or a yes/no,
/// and a text has no order or equality against any of them. Nested
/// comparisons are walked too. Apart from [`of`], which a read's condition
/// is judged by: there such a comparison is false and nothing is refused.
pub fn text_compared(e: &Expr, field: Reads<'_>) -> Vec<Case> {
    let mut found = Vec::new();
    walk_compared(e, e, field, &mut found);
    found
}

fn walk_compared(whole: &Expr, e: &Expr, field: Reads<'_>, found: &mut Vec<Case>) {
    let mut pair = |a: &Expr, b: &Expr| {
        for (text, other) in [(a, b), (b, a)] {
            let Expr::Path { path } = text else { continue };
            let Some((StorageKind::Text, n)) = field(path) else {
                continue;
            };
            let Ok(Some(kind)) = of(other, field) else {
                continue;
            };
            if n == path.len() && kind != Kind::Text {
                found.push(Case::TextCompared {
                    expr: super::print(whole),
                    field: path[n - 1].clone(),
                    declared: StorageKind::Text,
                    kind,
                });
            }
        }
    };
    match e {
        Expr::Cmp { lhs, rhs, .. } => pair(lhs, rhs),
        Expr::In { arg, list } => list.iter().for_each(|item| pair(arg, item)),
        _ => {}
    }
    // The arguments of `in_force` name another type's fields, not this one's.
    let elsewhere = matches!(
        e,
        Expr::Call {
            func: Func::InForce,
            ..
        }
    );
    if !elsewhere {
        super::children(e).for_each(|c| walk_compared(whole, c, field, found));
    }
}
