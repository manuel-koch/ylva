// Copyright © 2026 Manuel Koch
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Run-scoped accounting of provider-reported model request costs.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// Cost a provider reported for one completed model request.
#[derive(Debug, Clone, PartialEq)]
pub struct RequestCost {
    pub amount: f64,
    pub currency: String,
}

impl RequestCost {
    pub fn new(amount: f64, currency: impl Into<String>) -> Self {
        Self {
            amount,
            currency: currency.into(),
        }
    }
}

/// Shareable accumulator of [`RequestCost`] values, totalled per currency.
///
/// Clones share the same underlying totals. The ledger is in-memory only and
/// is never persisted.
#[derive(Debug, Clone, Default)]
pub struct CostLedger {
    totals: Arc<Mutex<BTreeMap<String, f64>>>,
}

impl CostLedger {
    /// Create an independent, empty ledger.
    pub fn new() -> Self {
        Self::default()
    }

    /// The ledger shared by every provider of this process unless a provider
    /// is given its own ledger.
    pub fn process() -> Self {
        static PROCESS_LEDGER: OnceLock<CostLedger> = OnceLock::new();
        PROCESS_LEDGER.get_or_init(CostLedger::new).clone()
    }

    /// Add one request cost. Non-finite amounts are ignored.
    pub fn record(&self, cost: RequestCost) {
        if !cost.amount.is_finite() {
            return;
        }
        let mut totals = self.totals.lock().unwrap_or_else(PoisonError::into_inner);
        *totals.entry(cost.currency).or_insert(0.0) += cost.amount;
    }

    /// One total per currency, ordered by currency code. Empty until a cost
    /// has been recorded.
    pub fn totals(&self) -> Vec<RequestCost> {
        let totals = self.totals.lock().unwrap_or_else(PoisonError::into_inner);
        totals
            .iter()
            .map(|(currency, amount)| RequestCost::new(*amount, currency.clone()))
            .collect()
    }

    /// Display text for the current totals, or `None` when nothing was
    /// recorded.
    pub fn totals_text(&self) -> Option<String> {
        format_cost_totals(&self.totals())
    }
}

/// Format totals as `<amount> <CUR>` with two decimals, joined with ` + `.
///
/// A non-zero amount below 0.01 shows as `<0.01 <CUR>`. Returns `None` for
/// an empty slice.
pub fn format_cost_totals(totals: &[RequestCost]) -> Option<String> {
    if totals.is_empty() {
        return None;
    }
    let text = totals
        .iter()
        .map(|total| {
            if total.amount > 0.0 && total.amount < 0.005 {
                format!("<0.01 {}", total.currency)
            } else {
                format!("{:.2} {}", total.amount, total.currency)
            }
        })
        .collect::<Vec<_>>()
        .join(" + ");
    Some(text)
}

/// Token counts the provider reported for one model request. `None` means
/// the provider sent no value, which is not the same as zero.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RequestTokenUsage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    /// Part of `input_tokens` the provider served from its prompt cache.
    pub cached_input_tokens: Option<u64>,
}

/// Shareable accumulator of [`RequestTokenUsage`] values.
///
/// Clones share the same underlying totals. Each total stays `None` until at
/// least one request reported it. The ledger is in-memory only.
#[derive(Debug, Clone, Default)]
pub struct TokenUsageLedger {
    totals: Arc<Mutex<RequestTokenUsage>>,
}

impl TokenUsageLedger {
    /// Create an independent, empty ledger.
    pub fn new() -> Self {
        Self::default()
    }

    /// The ledger shared by every provider of this process unless a provider
    /// is given its own ledger.
    pub fn process() -> Self {
        static PROCESS_LEDGER: OnceLock<TokenUsageLedger> = OnceLock::new();
        PROCESS_LEDGER.get_or_init(TokenUsageLedger::new).clone()
    }

    /// Add the tokens one request reported.
    pub fn record(&self, usage: RequestTokenUsage) {
        let mut guard = self.totals.lock().unwrap_or_else(PoisonError::into_inner);
        let totals = &mut *guard;
        for (total, reported) in [
            (&mut totals.input_tokens, usage.input_tokens),
            (&mut totals.output_tokens, usage.output_tokens),
            (&mut totals.cached_input_tokens, usage.cached_input_tokens),
        ] {
            if let Some(tokens) = reported {
                *total = Some(total.unwrap_or(0).saturating_add(tokens));
            }
        }
    }

    /// Record what grew since `recorded`, then remember `current` as recorded.
    ///
    /// A request reports cumulative values, possibly in several frames; this
    /// lets the ledger follow them as they arrive without double counting.
    pub fn record_growth(&self, recorded: &mut RequestTokenUsage, current: RequestTokenUsage) {
        let growth = |current: Option<u64>, recorded: Option<u64>| {
            current.map(|tokens| tokens.saturating_sub(recorded.unwrap_or(0)))
        };
        self.record(RequestTokenUsage {
            input_tokens: growth(current.input_tokens, recorded.input_tokens),
            output_tokens: growth(current.output_tokens, recorded.output_tokens),
            cached_input_tokens: growth(current.cached_input_tokens, recorded.cached_input_tokens),
        });
        *recorded = current;
    }

    pub fn totals(&self) -> RequestTokenUsage {
        *self.totals.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Display text for the current totals, or `None` when nothing was
    /// reported.
    pub fn totals_text(&self) -> Option<String> {
        format_token_totals(&self.totals())
    }
}

/// Footer form of the totals: `↑12.3K (66%) ↓2.4K`, where the percentage is
/// the cached share of the input tokens and is shown only when
/// `with_cached_share` is set and cache hits were reported.
pub fn format_footer_token_totals(
    totals: &RequestTokenUsage,
    with_cached_share: bool,
) -> Option<String> {
    let abbreviate = |tokens: u64| {
        super::token_estimate::format_token_estimate(usize::try_from(tokens).unwrap_or(usize::MAX))
    };
    let mut parts = Vec::new();
    if let Some(input_tokens) = totals.input_tokens {
        let mut text = format!("↑{}", abbreviate(input_tokens));
        if let (true, Some(cached_tokens), true) = (
            with_cached_share,
            totals.cached_input_tokens,
            input_tokens > 0,
        ) {
            let percent = (cached_tokens as f64 / input_tokens as f64 * 100.0).round();
            text.push_str(&format!(" ({percent:.0}%)"));
        }
        parts.push(text);
    }
    if let Some(output_tokens) = totals.output_tokens {
        parts.push(format!("↓{}", abbreviate(output_tokens)));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// Format totals as `12.3K in (8.1K cached, 66%) · 2.4K out`.
///
/// Parts the provider never reported are omitted; `None` when nothing was
/// reported at all.
pub fn format_token_totals(totals: &RequestTokenUsage) -> Option<String> {
    let abbreviate = |tokens: u64| {
        super::token_estimate::format_token_estimate(usize::try_from(tokens).unwrap_or(usize::MAX))
    };
    let mut parts = Vec::new();
    if let Some(input_tokens) = totals.input_tokens {
        let mut text = format!("{} in", abbreviate(input_tokens));
        if let Some(cached_tokens) = totals.cached_input_tokens {
            let detail = if input_tokens > 0 {
                let percent = (cached_tokens as f64 / input_tokens as f64 * 100.0).round();
                format!("{} cached, {percent:.0}%", abbreviate(cached_tokens))
            } else {
                format!("{} cached", abbreviate(cached_tokens))
            };
            text.push_str(&format!(" ({detail})"));
        }
        parts.push(text);
    }
    if let Some(output_tokens) = totals.output_tokens {
        parts.push(format!("{} out", abbreviate(output_tokens)));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_ledger_has_no_totals() {
        let ledger = CostLedger::new();
        assert!(ledger.totals().is_empty());
        assert_eq!(ledger.totals_text(), None);
    }

    #[test]
    fn record_accumulates_per_currency_in_sorted_order() {
        let ledger = CostLedger::new();
        ledger.record(RequestCost::new(0.25, "USD"));
        ledger.record(RequestCost::new(0.10, "EUR"));
        ledger.record(RequestCost::new(0.50, "USD"));
        let totals = ledger.totals();
        assert_eq!(totals.len(), 2);
        assert_eq!(totals[0].currency, "EUR");
        assert!((totals[0].amount - 0.10).abs() < 1e-9);
        assert_eq!(totals[1].currency, "USD");
        assert!((totals[1].amount - 0.75).abs() < 1e-9);
        assert_eq!(ledger.totals_text().unwrap(), "0.10 EUR + 0.75 USD");
    }

    #[test]
    fn zero_cost_is_recorded_and_non_finite_is_ignored() {
        let ledger = CostLedger::new();
        ledger.record(RequestCost::new(f64::NAN, "USD"));
        assert_eq!(ledger.totals_text(), None);
        ledger.record(RequestCost::new(0.0, "USD"));
        assert_eq!(ledger.totals_text().unwrap(), "0.00 USD");
    }

    #[test]
    fn tiny_non_zero_total_is_shown_as_below_one_cent() {
        let ledger = CostLedger::new();
        ledger.record(RequestCost::new(0.0004, "USD"));
        assert_eq!(ledger.totals_text().unwrap(), "<0.01 USD");
        ledger.record(RequestCost::new(0.0096, "USD"));
        assert_eq!(ledger.totals_text().unwrap(), "0.01 USD");
    }

    #[test]
    fn clones_share_totals_and_concurrent_recording_is_exact() {
        let ledger = CostLedger::new();
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let shared = ledger.clone();
                std::thread::spawn(move || {
                    for _ in 0..100 {
                        shared.record(RequestCost::new(0.01, "USD"));
                    }
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        assert!((ledger.totals()[0].amount - 8.0).abs() < 1e-6);
    }

    #[test]
    fn process_ledger_is_shared() {
        assert!(Arc::ptr_eq(
            &CostLedger::process().totals,
            &CostLedger::process().totals
        ));
    }

    #[test]
    fn token_ledger_is_empty_until_reported_and_accumulates() {
        let ledger = TokenUsageLedger::new();
        assert_eq!(ledger.totals_text(), None);
        ledger.record(RequestTokenUsage::default());
        assert_eq!(ledger.totals_text(), None);
        ledger.record(RequestTokenUsage {
            input_tokens: Some(10_000),
            output_tokens: Some(500),
            cached_input_tokens: Some(6_000),
        });
        ledger.record(RequestTokenUsage {
            input_tokens: Some(2_300),
            output_tokens: Some(1_900),
            cached_input_tokens: None,
        });
        assert_eq!(
            ledger.totals_text().unwrap(),
            "12.3K in (6K cached, 49%) · 2.4K out"
        );
    }

    #[test]
    fn token_text_omits_unreported_parts() {
        let only_output = RequestTokenUsage {
            output_tokens: Some(42),
            ..Default::default()
        };
        assert_eq!(format_token_totals(&only_output).unwrap(), "42 out");
        let no_cache = RequestTokenUsage {
            input_tokens: Some(900),
            output_tokens: Some(0),
            cached_input_tokens: None,
        };
        assert_eq!(format_token_totals(&no_cache).unwrap(), "900 in · 0 out");
        let zero_input = RequestTokenUsage {
            input_tokens: Some(0),
            cached_input_tokens: Some(0),
            ..Default::default()
        };
        assert_eq!(format_token_totals(&zero_input).unwrap(), "0 in (0 cached)");
    }

    #[test]
    fn footer_token_text_shows_cached_share_only_on_request() {
        let totals = RequestTokenUsage {
            input_tokens: Some(12_300),
            output_tokens: Some(2_400),
            cached_input_tokens: Some(8_118),
        };
        assert_eq!(
            format_footer_token_totals(&totals, true).unwrap(),
            "↑12.3K (66%) ↓2.4K"
        );
        assert_eq!(
            format_footer_token_totals(&totals, false).unwrap(),
            "↑12.3K ↓2.4K"
        );
        assert_eq!(
            format_footer_token_totals(&RequestTokenUsage::default(), true),
            None
        );
        let output_only = RequestTokenUsage {
            output_tokens: Some(7),
            ..Default::default()
        };
        assert_eq!(
            format_footer_token_totals(&output_only, true).unwrap(),
            "↓7"
        );
    }

    #[test]
    fn record_growth_adds_only_new_tokens_of_a_request() {
        let ledger = TokenUsageLedger::new();
        let mut recorded = RequestTokenUsage::default();
        ledger.record_growth(
            &mut recorded,
            RequestTokenUsage {
                input_tokens: Some(100),
                ..Default::default()
            },
        );
        ledger.record_growth(
            &mut recorded,
            RequestTokenUsage {
                input_tokens: Some(100),
                output_tokens: Some(20),
                cached_input_tokens: Some(40),
            },
        );
        assert_eq!(
            ledger.totals(),
            RequestTokenUsage {
                input_tokens: Some(100),
                output_tokens: Some(20),
                cached_input_tokens: Some(40),
            }
        );
    }
}
