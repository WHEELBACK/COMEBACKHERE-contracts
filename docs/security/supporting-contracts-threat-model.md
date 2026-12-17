# Supporting-contract threat model

These contracts are follow-up review material outside the current
[external audit scope](../audit-scope.md). This inventory does not expand the
audit engagement or certify the contracts. It records trust boundaries and review
priorities from the current source; review questions below are not confirmed
vulnerabilities. Report reproducible security findings privately using
[SECURITY.md](../../SECURITY.md).

## Threat classes and trust boundaries

The A–D labels match the audit scope's mapping of SECURITY.md:
**A** state-machine errors, **B** authorization/privilege escalation,
**C** integer/payment math, and **D** reentrancy/cross-contract calls.
Administrators, role administrators, users, arbiters, token contracts, and
contracts calling these modules cross distinct authorization boundaries. A
parameter named `admin` is not proof of authority: both `require_auth()` and
comparison with the stored role/identity matter.

| Contract / source | Assets and trusted roles | State machine | Failure modes and review priorities | Classes |
| --- | --- | --- | --- | --- |
| [fee-manager](../../contracts/fee-manager/src/lib.rs) | Deposited tokens, per-depositor balances, accumulated fees; admin configures fees/collects, depositor authorizes funding, external token executes transfers | Initialize once; deposits accrue balances/fees; collection resets accrued fees; pause/unpause gates operations | Check fee bounds, rounding, extreme amounts, balance conservation, and pause coverage. `collect_fees` resets the stored fees before the external transfer: review rollback and hostile-token behavior, plus persistent/instance TTL coverage. | A, B, C, D |
| [role-manager](../../contracts/role-manager/src/lib.rs) and [role helpers](../../contracts/role-manager/src/roles.rs) | Role membership and the ability for dependent contracts to authorize actions; stored admin grants/revokes, account authorizes `require_role` | Initialize; grant/revoke roles; pause state | Verify unknown roles/accounts fail closed, grants remain consistent with invariant checks, and revocation is effective for dependent contracts. A role lookup alone must not be confused with caller authentication. | A, B; C for counters/bounds, D for integration callers |
| [access-control](../../contracts/access-control/src/lib.rs) | Role memberships, role-admin relationships, role-admin accounts; role admins manage members and administrative delegation | Initialize default role; grant/revoke/renounce; change role-admin mappings | Review privilege cycles, self-administration, empty/default roles, initialization, and last-admin lockout. Exercise `require_any_role` and `require_all_roles` with empty and mixed role lists; validate cross-contract callers cannot substitute an unauthenticated account. | A, B, D; C for collection bounds |
| [recovery-manager](../../contracts/recovery-manager/src/lib.rs) | Internal balance ledger and `TotalRecovered`; accounts authorize their own deposits/partial settlements, admin is stored at initialization | Credit balance, then decrease it through positive partial settlements while increasing total recovered | This implementation updates accounting values; its deposit/settlement paths do not transfer tokens. Do not treat them as proof of custody. Review initialization requirements, checked arithmetic at both extremes, and atomic balance/total updates. | A, B, C; D if integrated with asset-transfer contracts |
| [time-lock](../../contracts/time-lock/src/lib.rs), [types](../../contracts/time-lock/src/types.rs) | Lock/proposal records, amounts, deadlines, and roles; admin manages/cancels, authorized depositor creates, beneficiary releases | Lock `Active → Released/Cancelled`; proposal `Active → Executed/Cancelled` | Check release at the exact timestamp boundary, early cancellation, role/pause matrices, duplicate execution, and deadline/ID overflow. The shown release path updates the lock record and emits an event; verify custody/transfer integration before treating that record as a token payout. | A, B, C; D for integration effects |
| [storage-layout](../../contracts/storage-layout/src/lib.rs) | Per-account balance records, storage layout, and mutation counter; account authorizes its balance writes; initialize is public | Initialize; set/adjust/clear balances; counter advances | Account-authenticated `set_balance` is an accounting primitive, not an asset-backed token supply. Review negative/overflow boundaries, counter overflow, missing keys, TTL, and schema compatibility before reuse in payment paths. | A, B, C; D for consumers |
| [escrow-vault](../../contracts/escrow-vault/src/lib.rs) | Escrowed tokens and configured recipient; stored admin chooses release/refund, depositor funds, token contract executes transfers | Initialized `Active`; deposit requires `Active`; release/refund end at `Released`/`Refunded`; a separate lock guards reentrancy | Review funding versus active/locked-state semantics, repeated deposits, release before funding, one-time terminal transfers, and admin trust. Release/refund set terminal state before transfer: verify rollback and reentrancy-lock behavior for failing or hostile tokens. | A, B, C, D |
| [dispute-resolver](../../contracts/dispute-resolver/src/lib.rs) | Dispute records, amount, arbiter decision, IDs; claimant opens/cancels, selected arbiter resolves | `Open` to claimant/respondent resolution or cancellation | Review arbiter binding, self-dispute/conflicting parties, terminal-state exclusivity, unauthorized resolution, amount/reason caps, and ID overflow. Record resolution does not itself establish that a settlement contract transferred funds; review that integration separately. | A, B, C; D for downstream settlement integration |

## Known coverage gaps and follow-up order

The backlog gap addressed here is the absence of a unified model for these eight
supporting contracts. Their existence, source comments, or local tests do not
establish an external audit result. Keep concrete findings linked to an issue or
private advisory; do not convert the questions above into unverified claims.

1. Review contracts that move tokens first (`fee-manager`, `escrow-vault`),
   including malicious/failing token calls and rollback of every state update.
2. Review shared authorization (`role-manager`, `access-control`) and the exact
   authentication performed by each consumer. A grant lookup does not authenticate
   the caller who supplied an address.
3. Check timing, terminal-state exclusivity, and authority for `time-lock` and
   `dispute-resolver`, including their connection to any real custody contract.
4. Validate accounting-only assumptions for `recovery-manager` and
   `storage-layout`; inspect amount/count bounds, initialization, TTL, and schema
   evolution before deploying them as financial components.

For each follow-up, record the source revision, actor permissions, invariant,
reproducible evidence, and disposition. Keep these priorities distinct from the
scope and findings of the current four-contract external audit.
