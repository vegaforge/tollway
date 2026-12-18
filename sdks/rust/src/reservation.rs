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

/// Everything the store changes together, behind one lock. Separate locks for
/// budgets and holds, taken in different orders by `hold`, `commit` and the
/// expiry sweep, could deadlock two threads.
struct Inner {
    budgets: HashMap<(String, String), BudgetState>,
    holds: HashMap<String, (Reservation, Instant)>,
    /// Never reused, so a new hold cannot take the id of a live one.
    next_id: u64,
    /// The cap for an `(asset, payee)` pair with no explicit limit.
    default_limit: u128,
}

/// In-memory reservation store, safe under concurrent use.
pub struct InMemoryReservationStore {
    inner: Mutex<Inner>,
    hold_ttl: Duration,
}

impl InMemoryReservationStore {
    /// `limit` caps every `(asset, payee)` pair that has no limit of its own.
    pub fn new(limit: u128, hold_ttl: Duration) -> Self {
        Self {
            inner: Mutex::new(Inner {
                budgets: HashMap::new(),
                holds: HashMap::new(),
                next_id: 0,
                default_limit: limit,
            }),
            hold_ttl,
        }
    }

    fn key(intent: &PaymentIntent) -> (String, String) {
        (intent.asset.clone(), intent.payee.clone())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().expect("poisoned")
    }
}

impl Inner {
    /// Drops holds past their TTL so a crash between hold and commit recovers.
    fn sweep(&mut self, now: Instant, ttl: Duration) {
        let expired: Vec<String> = self
            .holds
            .iter()
            .filter(|(_, (_, at))| now.duration_since(*at) > ttl)
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            self.drop_hold(&id, false);
        }
    }

    /// Removes a hold and gives its amount back. With `commit`, the amount
    /// becomes committed spend instead. `false` when there was no such hold.
    fn drop_hold(&mut self, id: &str, commit: bool) -> bool {
        let Some((reservation, _)) = self.holds.remove(id) else {
            return false;
        };
        if let Some(state) = self
            .budgets
            .get_mut(&InMemoryReservationStore::key(&reservation.intent))
        {
            state.held = state.held.saturating_sub(reservation.amount);
            if commit {
                state.committed = state.committed.saturating_add(reservation.amount);
            }
        }
        true
    }
}

/// Sets the cap for an `(asset, payee)` pair. Spend and holds already recorded
/// for the pair are kept.
pub fn set_budget_limit(store: &InMemoryReservationStore, asset: &str, payee: &str, limit: u128) {
    let mut inner = store.lock();
    inner
        .budgets
        .entry((asset.into(), payee.into()))
        .and_modify(|state| state.limit = limit)
        .or_insert(BudgetState {
            committed: 0,
            held: 0,
            limit,
        });
}

impl ReservationStore for InMemoryReservationStore {
    fn hold(&self, intent: &PaymentIntent, amount: u128) -> Result<HoldResult, String> {
        let now = Instant::now();
        let mut inner = self.lock();
        inner.sweep(now, self.hold_ttl);
        let default_limit = inner.default_limit;
        let state = inner
            .budgets
            .entry(Self::key(intent))
            .or_insert(BudgetState {
                committed: 0,
                held: 0,
                limit: default_limit,
            });
        // Held amounts count against the cap, and an amount large enough to
        // overflow the sum is over the cap by definition.
        let total = state
            .committed
            .checked_add(state.held)
            .and_then(|spent| spent.checked_add(amount));
        match total {
            Some(total) if total <= state.limit => {}
            _ => {
                return Ok(HoldResult::Denied {
                    reason: "spend-exceeded".into(),
                })
            }
        }
        state.held += amount;
        let id = format!("res-{}", inner.next_id);
        inner.next_id += 1;
        let reservation = Reservation {
            id: id.clone(),
            intent: intent.clone(),
            amount,
        };
        inner.holds.insert(id, (reservation.clone(), now));
        Ok(HoldResult::Held(reservation))
    }

    fn commit(&self, reservation: &Reservation) -> Result<(), String> {
        self.lock().drop_hold(&reservation.id, true);
        Ok(())
    }

    fn release(&self, reservation: &Reservation) -> Result<(), String> {
        self.lock().drop_hold(&reservation.id, false);
        Ok(())
    }

    fn held_and_committed(&self, asset: &str, payee: &str) -> Result<(u128, u128), String> {
        let inner = self.lock();
        match inner.budgets.get(&(asset.to_string(), payee.to_string())) {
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
        let commits = handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .filter(|committed| *committed)
            .count();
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
        assert!(matches!(
            store.hold(&intent(), 1).unwrap(),
            HoldResult::Held(_)
        ));
    }
    fn held(store: &InMemoryReservationStore, amount: u128) -> Reservation {
        match store.hold(&intent(), amount).unwrap() {
            HoldResult::Held(r) => r,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_new_hold_never_reuses_the_id_of_a_live_one() {
        let store = InMemoryReservationStore::new(100, Duration::from_secs(60));
        let a = held(&store, 1);
        let b = held(&store, 2);
        store.release(&a).unwrap();
        let c = held(&store, 4);
        assert_ne!(b.id, c.id);
        // Committing b must not touch c.
        store.commit(&b).unwrap();
        let (held_now, committed) = store.held_and_committed("C", "G").unwrap();
        assert_eq!((held_now, committed), (4, 2));
    }

    #[test]
    fn the_limit_given_to_new_caps_a_pair_with_no_limit_of_its_own() {
        let store = InMemoryReservationStore::new(5, Duration::from_secs(60));
        held(&store, 5);
        assert!(matches!(
            store.hold(&intent(), 1).unwrap(),
            HoldResult::Denied { .. }
        ));
    }

    #[test]
    fn an_amount_that_overflows_the_sum_is_denied_not_wrapped() {
        let store = InMemoryReservationStore::new(u128::MAX, Duration::from_secs(60));
        held(&store, 10);
        assert!(matches!(
            store.hold(&intent(), u128::MAX).unwrap(),
            HoldResult::Denied { .. }
        ));
    }

    #[test]
    fn an_expired_hold_gives_its_amount_back() {
        let store = InMemoryReservationStore::new(5, Duration::from_millis(20));
        held(&store, 5);
        thread::sleep(Duration::from_millis(60));
        assert!(matches!(
            store.hold(&intent(), 5).unwrap(),
            HoldResult::Held(_)
        ));
    }

    #[test]
    fn changing_a_limit_keeps_what_is_already_held_and_committed() {
        let store = InMemoryReservationStore::new(10, Duration::from_secs(60));
        let r = held(&store, 4);
        store.commit(&r).unwrap();
        held(&store, 3);
        set_budget_limit(&store, "C", "G", 8);
        assert_eq!(store.held_and_committed("C", "G").unwrap(), (3, 4));
        assert!(matches!(
            store.hold(&intent(), 2).unwrap(),
            HoldResult::Denied { .. }
        ));
    }

    #[test]
    fn mixed_hold_commit_release_from_many_threads_finishes_and_adds_up() {
        let store = Arc::new(InMemoryReservationStore::new(
            1_000,
            Duration::from_secs(60),
        ));
        let handles: Vec<_> = (0..8)
            .map(|worker| {
                let store = Arc::clone(&store);
                thread::spawn(move || {
                    let mut committed = 0u128;
                    for round in 0..200 {
                        if let HoldResult::Held(r) = store.hold(&intent(), 1).unwrap() {
                            if (worker + round) % 2 == 0 {
                                store.commit(&r).unwrap();
                                committed += 1;
                            } else {
                                store.release(&r).unwrap();
                            }
                        }
                    }
                    committed
                })
            })
            .collect();
        let total: u128 = handles.into_iter().map(|h| h.join().unwrap()).sum();
        assert_eq!(store.held_and_committed("C", "G").unwrap(), (0, total));
    }
}
