# compliance-client

Re-exports the auto-generated Soroban cross-contract client for the
`Compliance` contract (`ComplianceContractClient`, aliased as `ComplianceClient`),
so other contracts (e.g. `Treasury`, via `SettlementWorkflow`) can call
`is_allowed` without duplicating the ABI binding boilerplate.

## `require_allowed` error mapping

`ComplianceClient::require_allowed` is the ergonomic wrapper most callers
should use instead of matching on `is_allowed` by hand:

```rust
pub fn require_allowed<E>(&self, address: &Address, error: E) -> Result<(), E>
```

It maps the compliance result onto a caller-supplied error type `E`:

| Compliance outcome                              | Return value                         |
| ----------------------------------------------- | ------------------------------------ |
| `is_allowed(address)` returns `true`            | `Ok(())`                             |
| `is_allowed(address)` returns `false` (blocked or never allowed) | `Err(error)`, the value you passed in |
| Cross-contract call fails or panics             | No `Result` is returned. The calling transaction aborts. |
| Compliance contract is paused                   | Same as above: `Ok(())` or `Err(error)` based on the allow/block state. Pause is not checked by `is_allowed`. |

`require_allowed` only maps a `false` answer. A failed call is not converted
into `Err(error)`. Callers that need a compliance outage to be distinguishable
from a blocked address must handle that at the transaction level, not in
`require_allowed`.

`require_allowed_for_treasury(&address)` is a convenience over the same check
that always returns `TreasuryError::ComplianceCheckFailed` on a `false`
answer, from the `multisig` crate:

| Compliance outcome                 | Return value                                      |
| ---------------------------------- | ------------------------------------------------- |
| `is_allowed(address)` is `true`    | `Ok(())`                                          |
| `is_allowed(address)` is `false`   | `Err(TreasuryError::ComplianceCheckFailed)`       |
| Cross-contract call fails or panics | Transaction aborts, as above                     |

### Rust example

```rust
use compliance_client::ComplianceClient;
use multisig::TreasuryError;
use soroban_sdk::{Address, Env};

fn check_signer(env: &Env, compliance_id: &Address, signer: &Address) -> Result<(), TreasuryError> {
    let compliance = ComplianceClient::new(env, compliance_id);

    // Returns Err(TreasuryError::ComplianceCheckFailed) if blocked or not allowed.
    compliance.require_allowed_for_treasury(signer)?;

    // Or, with your own error type:
    // compliance.require_allowed(signer, TreasuryError::UnauthorizedSigner)?;
    Ok(())
}
```

These match the behavior exercised in
`tests/require_allowed_failure_paths_test.rs`.

### TypeScript example (off-chain)

The `require_allowed` wrapper is on-chain Rust only. Off-chain services get
the same `bool` from `is_allowed` and apply the mapping themselves. Use the
`invoke` helper from
[`docs/typescript-integration-examples.md`](../../docs/typescript-integration-examples.md):

```ts
export async function isMerchantAllowed(complianceContract: string, merchant: string): Promise<boolean> {
  // A thrown error here means the call failed. It does not mean "blocked".
  return invoke<boolean>({
    contractId: complianceContract,
    method: "is_allowed",
    args: { address: merchant },
  });
}
```

## Cross-contract call failure modes

Soroban cross-contract calls have no network-style timeout or retry semantics —
a call either completes synchronously within the current transaction or the
whole invocation aborts. When calling `is_allowed` through this client, callers
should be aware of:

- **Compliance contract not deployed / wrong contract ID** — the call fails
  immediately and the calling transaction aborts, rolling back any state
  changes made earlier in the same transaction.
- **Compliance contract paused** — `is_allowed` does not check the contract's
  `Paused` flag (only administrative mutations like `allow_address` /
  `block_address` do), so it still returns its normal `bool` result while paused.
- **Compliance contract panics** — the panic propagates through the call
  boundary and aborts the calling transaction, identical to a missing-contract
  failure. There is no automatic retry; a fresh transaction must be resubmitted
  by the off-chain orchestrator after the underlying issue is resolved.

See `ARCHITECTURE.md` at the repo root for the full cross-contract call map and
failure-mode documentation.
