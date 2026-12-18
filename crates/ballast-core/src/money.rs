//! Currency handling.
//!
//! Ballast never uses floating point for money. Amounts are
//! [`Decimal`]s and are serialised as strings. Rounding happens only when an
//! amount is formatted for display; stored amounts keep full precision.

use rust_decimal::{Decimal, RoundingStrategy};

use crate::{Error, Result};

/// Validates an ISO 4217 style currency code: three upper-case ASCII letters.
pub fn validate_currency(code: &str, context: &str) -> Result<()> {
    if code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase()) {
        Ok(())
    } else {
        Err(Error::invalid(
            context,
            format!("{code:?} is not a currency code"),
            "use a three-letter ISO 4217 code such as GBP, USD or EUR",
        ))
    }
}

/// The symbol used when displaying an amount, or the code followed by a space.
pub fn symbol(currency: &str) -> String {
    match currency {
        "GBP" => "£".to_string(),
        "USD" => "$".to_string(),
        "EUR" => "€".to_string(),
        "JPY" => "¥".to_string(),
        other => format!("{other} "),
    }
}

/// Rounds for display: two decimal places, or four when a non-zero amount
/// would otherwise display as zero. Ties round away from zero.
pub fn display_round(amount: Decimal) -> Decimal {
    let two = amount.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero);
    if two.is_zero() && !amount.is_zero() {
        amount.round_dp_with_strategy(4, RoundingStrategy::MidpointAwayFromZero)
    } else {
        two
    }
}

/// Formats an amount for display, such as `£3.42`.
pub fn format(amount: Decimal, currency: &str) -> String {
    let r = display_round(amount);
    // A non-zero amount too small to show must not read as zero.
    if r.is_zero() && !amount.is_zero() {
        let sign = if amount.is_sign_negative() { "-" } else { "" };
        return format!("{sign}<{}0.0001", symbol(currency));
    }
    let (sign, abs) = if r.is_sign_negative() && !r.is_zero() {
        ("-", -r)
    } else {
        ("", r)
    };
    let mut abs = abs;
    if abs.scale() < 2 {
        abs.rescale(2);
    }
    format!("{sign}{}{abs}", symbol(currency))
}

/// Formats a percentage held as a decimal number of percent, such as
/// `1800%` or `12.5%`.
pub fn format_percent(percent: Decimal) -> String {
    let r = percent.round_dp_with_strategy(1, RoundingStrategy::MidpointAwayFromZero);
    format!("{}%", r.normalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap_or_default()
    }

    #[test]
    fn formats_pounds() {
        assert_eq!(format(d("3.4231"), "GBP"), "£3.42");
        assert_eq!(format(d("0.18"), "GBP"), "£0.18");
        assert_eq!(format(d("2"), "GBP"), "£2.00");
        assert_eq!(format(d("0.000049"), "USD"), "<$0.0001");
        assert_eq!(format(d("0"), "USD"), "$0.00");
        assert_eq!(format(d("0.00049"), "USD"), "$0.0005");
        assert_eq!(format(d("-1.005"), "EUR"), "-€1.01");
        assert_eq!(format(d("1"), "CHF"), "CHF 1.00");
    }

    #[test]
    fn percent() {
        assert_eq!(format_percent(d("1800")), "1800%");
        assert_eq!(format_percent(d("12.55")), "12.6%");
        assert_eq!(format_percent(d("-3.0")), "-3%");
    }

    #[test]
    fn currency_codes() {
        assert!(validate_currency("GBP", "x").is_ok());
        assert!(validate_currency("gbp", "x").is_err());
        assert!(validate_currency("POUND", "x").is_err());
    }
}
