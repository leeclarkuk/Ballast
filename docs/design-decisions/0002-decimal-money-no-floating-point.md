# ADR 0002: Decimal money and no floating point

Status: Accepted
Date: 2026-12-18

## Context

Ballast's most visible output is a cost: "£0.17 to £3.30 per task, an increase of 1800%". Policies set limits on costs and on percentage increases, and a limit is compared with a computed figure. Binary floating point cannot represent most decimal fractions exactly, so sums of small prices drift, equality fails in surprising ways, and the same arithmetic can differ in the last digit between platforms and compilers. For a gate that is meant to be reproducible, a figure that differs by a rounding error between two runs is a defect.

Token prices are small (a price per million tokens), quantities are large (millions of tokens), and per-call prices can be fractions of a penny. These are the conditions in which floating-point error is most visible.

## Decision

All monetary amounts, quantities that are priced, prices and percentages are `rust_decimal::Decimal`. No floating-point type is used for any of them.

- Decimals are serialised as strings in JSON and YAML, and policies accept numbers or quoted strings. Quoting keeps exact precision.
- Calculation uses checked arithmetic. If a multiplication or division would overflow, the line is reported as unpriced with the reason. Sums saturate, so they cannot panic.
- Nothing is rounded during calculation, except that cost per run and per successful task are rounded to ten decimal places. Display rounding is separate: two decimal places, or four if a non-zero amount would otherwise show as zero, with ties rounded away from zero.
- The random number generator for the simulator builds its unit-interval draws from integer bits, so even simulated failure rates avoid floating point.
- A missing price is never zero (see [ADR 0003](0003-evidence-basis-model.md) for how unknowns are carried). Currencies are never converted.

We considered integer minor units (pence) and a big-decimal crate. Integer pence cannot hold a price of £0.000012 per vCPU-second. A big-decimal crate would be exact beyond need, and slower.

## Consequences

- Cost figures are reproducible to the digit, on every platform.
- Documents hold decimals as strings, so a consumer needs to parse them. The JSON Schemas describe this.
- `Decimal` has a fixed range (a 96-bit integer and a scale up to 28). A pathological catalogue or trace could overflow it. We detect that and report it as unpriced instead of wrapping.
- Decimal arithmetic is slower than floating point. For the sizes Ballast handles this has not mattered; it is a candidate to measure if large traces become a problem.
- Authors of catalogues must remember to quote prices. An unquoted YAML number is read as a float first, which could lose precision before Ballast sees it.
