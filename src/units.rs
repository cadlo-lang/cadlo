use crate::syntax::{Diagnostic, Span, UnitAnn};
use std::collections::BTreeMap;

/// A product of named unit factors, such as `W/K`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Unit {
    factors: BTreeMap<String, i32>,
}

impl Unit {
    pub fn parse(annotation: &UnitAnn) -> Result<Self, Diagnostic> {
        Self::parse_text(&annotation.text, annotation.span)
    }

    pub fn parse_text(text: &str, span: Span) -> Result<Self, Diagnostic> {
        let mut unit = Self::default();
        let mut rest = text;
        let mut divide = false;
        while !rest.is_empty() {
            let end = rest.find(['/', '*']).unwrap_or(rest.len());
            let name = &rest[..end];
            if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_alphabetic()) {
                return Err(Diagnostic::new(
                    "E0220",
                    span,
                    format!("invalid unit '{text}'"),
                ));
            }
            *unit.factors.entry(name.to_owned()).or_insert(0) += if divide { -1 } else { 1 };
            rest = &rest[end..];
            if let Some(separator) = rest.chars().next() {
                divide = separator == '/';
                rest = &rest[1..];
            }
        }
        unit.factors.retain(|_, power| *power != 0);
        Ok(unit)
    }

    /// Each unit name with its exponent, such as `W` 1 and `K` -1 for `W/K`.
    pub fn factors(&self) -> &BTreeMap<String, i32> {
        &self.factors
    }

    pub fn dimensionless() -> Self {
        Self::default()
    }

    pub fn is_dimensionless(&self) -> bool {
        self.factors.is_empty()
    }

    pub fn mul(&self, other: &Self) -> Self {
        let mut unit = self.clone();
        for (name, power) in &other.factors {
            *unit.factors.entry(name.clone()).or_insert(0) += power;
        }
        unit.factors.retain(|_, power| *power != 0);
        unit
    }

    pub fn div(&self, other: &Self) -> Self {
        let mut unit = self.clone();
        for (name, power) in &other.factors {
            *unit.factors.entry(name.clone()).or_insert(0) -= power;
        }
        unit.factors.retain(|_, power| *power != 0);
        unit
    }

    pub fn display(&self) -> String {
        if self.factors.is_empty() {
            return "1".into();
        }
        let mut positive = Vec::new();
        let mut negative = Vec::new();
        for (name, power) in &self.factors {
            let target = if *power > 0 {
                &mut positive
            } else {
                &mut negative
            };
            if power.abs() == 1 {
                target.push(name.clone());
            } else {
                target.push(format!("{name}^{}", power.abs()));
            }
        }
        let head = if positive.is_empty() {
            "1".into()
        } else {
            positive.join("*")
        };
        if negative.is_empty() {
            head
        } else {
            format!("{head}/{}", negative.join("/"))
        }
    }
}
