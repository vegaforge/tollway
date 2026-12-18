//! Concurrency-safe budget reservations: hold before paying, commit on
//! success, release on failure.
//!
//! Mirrors `held` / `commitHeld` / `releaseHeld` in
//! `packages/client/src/index.ts`. Concurrent payments can never jointly
//! exceed a budget. Ambiguous settle outcome keeps the hold (TS behaviour);
//! only a provable failure releases it. Expiry (`hold_ttl`) recovers a crash
//! between hold and commit (issue #357).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// What is being paid, as the policy engine sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentIntent {
    pub payee: String,
    pub resource: String,
    pub amount: String,
    pub asset: String,
    pub model: String,
}

/// A live hold against a budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reservation {
    pub id: String,
    pub intent: PaymentIntent,
    pub amount: u128,
}

/// The result of trying to hold: admitted or denied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HoldResult {
    Held(Reservation),
    Denied { reason: String },
}

/// Reservation store. In-memory is safe under concurrent use.
pub trait ReservationStore: Send + Sync {
    /// Holds `amount` if the budget (including in-flight holds) allows it.
    fn hold(&self, intent: &PaymentIntent, amount: u128) -> Result<HoldResult, String>;
    /// Makes a hold final. Idempotent.
    fn commit(&self, reservation: &Reservation) -> Result<(), String>;
    /// Gives a hold back. Idempotent. Only for a payment that did not settle.
    fn release(&self, reservation: &Reservation) -> Result<(), String>;
    /// Sum of live holds plus committed spend for `asset`/`payee`.
    fn held_and_committed(&self, asset: &str, payee: &str) -> Result<(u128, u128), String>;
}

struct BudgetState {
    committed: u128,
    held: u128,
    limit: u128,
}

/// In-memory reservation store, safe under concurrent use.
pub struct InMemoryReservationStore {
    budgets: Mutex<HashMap<(String, String), BudgetState>>,
    holds: Mutex<HashMap<String, Reservation>>,
    hold_times: Mutex<HashMap<String, Instant>>,
    hold_ttl: Duration,
}

impl InMemoryReservationStore {
    pub fn new(limit: u128, hold_ttl: Duration) -> Self {
        Self {
            budgets: Mutex::new(HashMap::new()),
            holds: Mutex::new(HashMap::new()),
            hold_times: Mutex::new(HashMap::new()),
            hold_ttl,
        }
        .with_limit("*", "*", limit)
    }

    fn with_limit(self, asset: &str, payee: &str, limit: u128) -> Self {
        set_budget_limit(&self, asset, payee, limit);
        self
    }

    fn key(intent: &PaymentIntent) -> (String, String) {
        (intent.asset.clone(), intent.payee.clone())
    }

    /// Drops holds past their TTL so a crash between hold and commit recovers.
    fn sweep(&self, now: Instant) {
        let mut holds = self.holds.lock().expect("poisoned");
        let mut times = self.hold_times.lock().expect("poisoned");
        let mut budgets = self.budgets.lock().expect("poisoned");
        let ttl = self.hold_ttl;
        let expired: Vec<String> = times
            .iter()
            .filter(|(_, at)| now.duration_since(**at) > ttl)
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            times.remove(&id);
            if let Some(reservation) = holds.remove(&id) {
                let key = Self::key(&reservation.intent);
                if let Some(state) = budgets.get_mut(&key) {
                    state.held = state.held.saturating_sub(reservation.amount);
                }
            }
        }
    }
}

/// Sets the budget cap for an `(asset, payee)` pair. `"*"` matches all.
pub fn set_budget_limit(store: &InMemoryReservationStore, asset: &str, payee: &str, limit: u128) {
    let mut budgets = store.budgets.lock().expect("poisoned");
    budgets.insert((asset.into(), payee.into()), BudgetState {
        committed: 0,
        held: 0,
        limit,
    });
}

impl ReservationStore for InMemoryReservationStore {
    fn hold(&self, intent: &PaymentIntent, amount: u128) -> Result<HoldResult, String> {
        let now = Instant::now();
        self.sweep(now);
        let key = Self::key(intent);
        let mut budgets = self.budgets.lock().expect("poisoned");
        let state = budgets.entry(key).or_insert(BudgetState {
            committed: 0,
            held: 0,
            limit: u128::MAX,
        });
        // Hold checks the policy with held amounts included.
        if state.committed + state.held + amount > state.limit {
            return Ok(HoldResult::Denied {
                reason: "spend-exceeded".into(),
            });
        }
        state.held += amount;
        let mut holds = self.holds.lock().expect("poisoned");
        let id = format!("res-{}", holds.len());
        let reservation = Reservation {
            id: id.clone(),
            intent: intent.clone(),
            amount,
        };
        holds.insert(id.clone(), reservation.clone());
        self.hold_times.lock().expect("poisoned").insert(id, now);
        Ok(HoldResult::Held(reservation))
    }

    fn commit(&self, reservation: &Reservation) -> Result<(), String> {
        let mut holds = self.holds.lock().expect("poisoned");
        if holds.remove(&reservation.id).is_none() {
            return Ok(());
        }
        self.hold_times.lock().expect("poisoned").remove(&reservation.id);
        let key = Self::key(&reservation.intent);
        let mut budgets = self.budgets.lock().expect("poisoned");
        if let Some(state) = budgets.get_mut(&key) {
            state.held = state.held.saturating_sub(reservation.amount);
            state.committed = state.committed.saturating_add(reservation.amount);
        }
        Ok(())
    }

    fn release(&self, reservation: &Reservation) -> Result<(), String> {
        let mut holds = self.holds.lock().expect("poisoned");
        if holds.remove(&reservation.id).is_none() {
            return Ok(());
        }
        self.hold_times.lock().expect("poisoned").remove(&reservation.id);
        let key = Self::key(&reservation.intent);
        let mut budgets = self.budgets.lock().expect("poisoned");
        if let Some(state) = budgets.get_mut(&key) {
            state.held = state.held.saturating_sub(reservation.amount);
        }
        Ok(())
    }

    fn held_and_committed(&self, asset: &str, payee: &str) -> Result<(u128, u128), String> {
        let budgets = self.budgets.lock().expect("poisoned");
        match budgets.get(&(asset.to_string(), payee.to_string())) {
            Some(state) => Ok((state.held, state.committed)),
            None => Ok((0, 0)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    fn intent() -> PaymentIntent {
        PaymentIntent {
            payee: "G".into(),
            resource: "/r".into(),
            amount: "1".into(),
            asset: "C".into(),
            model: "x402".into(),
        }
    }

    #[test]
    fn hold_commit_release_idempotent() {
        let store = InMemoryReservationStore::new(10, Duration::from_secs(60));
        set_budget_limit(&store, "C", "G", 10);
        let res = match store.hold(&intent(), 3).unwrap() {
            HoldResult::Held(r) => r,
            other => panic!("{other:?}"),
        };
        store.commit(&res).unwrap();
        store.commit(&res).unwrap();
        let (_, committed) = store.held_and_committed("C", "G").unwrap();
        assert_eq!(committed, 3);
        store.release(&res).unwrap();
    }

    #[test]
    fn hundred_concurrent_payments_fit_ten() {
        let store = Arc::new(InMemoryReservationStore::new(10, Duration::from_secs(60)));
        set_budget_limit(&store, "C", "G", 10);
        let mut handles = Vec::new();
        for _ in 0..100 {
            let store = Arc::clone(&store);
            handles.push(thread::spawn(move || {
                match store.hold(&intent(), 1).unwrap() {
                    HoldResult::Held(r) => {
                        store.commit(&r).unwrap();
                        true
                    }
                    HoldResult::Denied { .. } => false,
                }
            }));
        }
        let commits = handles.into_iter().filter(|h| h.join().unwrap()).count();
        assert!(commits <= 10, "over-spend: {commits} commits");
        let (_, committed) = store.held_and_committed("C", "G").unwrap();
        assert_eq!(committed, commits as u128);
    }

    #[test]
    fn failed_settlement_releases_hold() {
        let store = InMemoryReservationStore::new(5, Duration::from_secs(60));
        set_budget_limit(&store, "C", "G", 5);
        let res = match store.hold(&intent(), 5).unwrap() {
            HoldResult::Held(r) => r,
            other => panic!("{other:?}"),
        };
        assert!(matches!(
            store.hold(&intent(), 1).unwrap(),
            HoldResult::Denied { .. }
        ));
        store.release(&res).unwrap();
        assert!(matches!(store.hold(&intent(), 1).unwrap(), HoldResult::Held(_)));
    }
}
