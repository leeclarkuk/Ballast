//! Decimal cost engine and versioned pricing catalogue for Ballast.
//!
//! * [`Catalogue`] is the `PricingCatalogue` YAML document.
//! * [`price`] turns a trace and a catalogue into a [`ballast_core::compare::CostReport`].
//!
//! Money is always [`rust_decimal::Decimal`]. A missing price is never
//! treated as zero: the line is reported as unpriced and the report's
//! `total` is left empty.

pub mod catalogue;
pub mod price;

pub use catalogue::Catalogue;
pub use price::price;

/// The JSON Schema of the pricing catalogue document.
pub fn catalogue_schema() -> serde_json::Value {
    let schema = schemars::schema_for!(Catalogue);
    serde_json::to_value(&schema).unwrap_or(serde_json::Value::Null)
}

#[cfg(test)]
mod tests {
    #[test]
    fn schema_describes_catalogue() {
        let s = super::catalogue_schema();
        assert!(
            s.get("properties")
                .is_some_and(|p| p.get("currency").is_some())
        );
    }
}
