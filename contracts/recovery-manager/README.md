# recovery-manager

Soroban contract that tracks per-account recoverable balances and records how
much has been recovered through partial settlements.

Crate: `comebackhere-recovery-manager` (`contracts/recovery-manager`).
Error codes and their ranges: [ARCHITECTURE.md](../../ARCHITECTURE.md#recovery-manager-contract-recoveryerror--range-18).

## Entry points

| Function | Auth | Returns | Mutates state | Notes |
|---|---|---|---|---|
| `initialize(admin)` | `admin` | `()` | Yes | One-time. Stores admin and sets `TotalRecovered = 0`. |
| `deposit(from, amount)` | `from` | new balance | Yes | Adds `amount` to `from`'s balance. |
| `balance(account)` | none | `i128` | No | `0` if the account has no balance. |
| `total_recovered()` | none | `i128` | No | Sum of all settled amounts. |
| `partial_settle(account, amount)` | `account` | remaining balance | Yes | Moves `amount` from the balance into `TotalRecovered`. |
| `preview_partial_settle(account, amount)` | none | remaining balance | No | Same checks as `partial_settle`, without writing. |

## Storage

| Key | Storage | Value | Purpose |
|---|---|---|---|
| `Admin` | Instance | `Address` | Set once by `initialize`. |
| `Balance(Address)` | Persistent | `i128` | Recoverable balance per account. |
| `TotalRecovered` | Instance | `i128` | Running total of settled amounts. |

## Events

Events are published with `env.events().publish(topics, data)`. Every event is
emitted only after the state change it describes has been written.

| Event | Topics | Data | Emitted by |
|---|---|---|---|
| `recovery_manager_initialized` | `(Symbol)` | `(admin: Address, total_recovered: i128)` | `initialize` |
| `deposit` | `(Symbol, from: Address)` | `(amount: i128, new_balance: i128)` | `deposit` |
| `partial_settle` | `(Symbol, account: Address)` | `(amount: i128, remaining_balance: i128, new_total_recovered: i128)` | `partial_settle` |

Read-only calls (`balance`, `total_recovered`, `preview_partial_settle`) emit no
events. A failed call returns an error and emits nothing, because Soroban rolls
back events along with state on error.

## Errors

| Code | Name | When |
|---|---|---|
| 2 | `AlreadyInitialized` | `initialize` called a second time |
| 4 | `InvalidAmount` | `amount <= 0` in `deposit`, `partial_settle` or `preview_partial_settle` |
| 5 | `InsufficientBalance` | `partial_settle` or `preview_partial_settle` with `amount > balance` |
| 6 | `ArithmeticUnderflow` | Checked subtraction failed in settlement (unreachable while `amount <= balance` holds) |
| 7 | `ArithmeticOverflow` | Checked addition overflowed `i128` in `deposit` (balance) or `partial_settle` (`TotalRecovered`) |

Codes 1, 3 and 8 are reserved and are not returned by any current entry point.

## Invariants

1. **Non-negative balances.** `deposit` only accepts `amount > 0`. `partial_settle`
   only accepts `0 < amount <= balance`. Therefore every stored balance is `>= 0`.
2. **Conservation.** A successful `partial_settle` reduces `Balance(account)` by
   exactly `amount` and increases `TotalRecovered` by exactly `amount`. The sum of
   all balances plus `TotalRecovered` changes only through `deposit`, which
   increases it by `amount`.
3. **Monotonic total.** `TotalRecovered` never decreases. No entry point subtracts
   from it.
4. **No silent wrap or panic on arithmetic.** All additions and subtractions use
   `checked_*` and return a typed error on overflow or underflow.
5. **Atomic failure.** Any error returned before the writes leaves balances and
   `TotalRecovered` unchanged. The contract writes the balance first, then
   `TotalRecovered`, after all checks have passed.
6. **Single initialization.** `initialize` succeeds at most once.

## Known limitations

- `initialize` stores the admin, but no entry point checks it. Any account can
  settle its own balance (`partial_settle` requires only that account's auth). Do
  not treat `Admin` as an access-control boundary until an admin-gated path exists.
- Balances are keyed by `Address` and held in persistent storage, so an account's
  balance is never checked against any external token. The contract tracks
  accounting only. It does not move tokens.
- `deposit` and `partial_settle` do not extend storage TTL. Persistent entries may
  expire on the network's TTL schedule.

## Testing

Tests live in `src/lib.rs` (`mod test`) and `tests/partial_settlement_underflow_test.rs`.
A fuzz target is at `fuzz/fuzz_targets/partial_settlement.rs`.

```sh
cargo test -p comebackhere-recovery-manager
```
