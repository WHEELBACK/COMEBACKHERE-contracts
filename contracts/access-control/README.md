# Access-Control Contract

The Access-Control contract is a role registry. It records which addresses hold which role (a Soroban `Symbol`), and which account (or role) is allowed to grant and revoke each role. Other contracts call `require_role`, `require_any_role`, or `require_all_roles` to gate their own privileged entrypoints.

Source of truth: [`src/lib.rs`](src/lib.rs). Where this README and the source disagree, the source wins.

## Entrypoints

| Function | Auth Required | Parameters | Returns | Errors |
|----------|---------------|------------|---------|--------|
| `initialize` | None (see [Known limitations](#known-limitations)) | `admin: Address` | `()` | `AlreadyInitialized` |
| `has_role` | None | `role: Symbol, account: Address` | `bool` | None |
| `get_role_admin` | None | `role: Symbol` | `Symbol` | `RoleAdminRoleNotSet` |
| `get_role_admin_account` | None | `role: Symbol` | `Address` | `RoleAdminNotSet` |
| `grant_role` | Role admin account (`require_auth`) | `role: Symbol, account: Address` | `()` | `InvalidRole`, `RoleAdminRoleNotSet`, `RoleAdminNotSet`, `Unauthorized`, `RoleAlreadyGranted` |
| `revoke_role` | Role admin account (`require_auth`) | `role: Symbol, account: Address` | `()` | `InvalidRole`, `RoleAdminRoleNotSet`, `RoleAdminNotSet`, `Unauthorized`, `RoleNotGranted` |
| `renounce_role` | `account` (`require_auth`) | `role: Symbol, account: Address` | `()` | `InvalidRole`, `RoleNotGranted` |
| `set_role_admin` | Role admin account (`require_auth`) | `role: Symbol, admin_role: Symbol` | `()` | `InvalidRole`, `RoleAdminRoleNotSet`, `RoleAdminNotSet`, `Unauthorized` |
| `set_role_admin_account` | Role admin account (`require_auth`) | `role: Symbol, admin: Address` | `()` | `InvalidRole`, `RoleAdminRoleNotSet`, `RoleAdminNotSet`, `Unauthorized` |
| `require_role` | None (the caller must authenticate `account` itself) | `role: Symbol, account: Address` | `()` | `Unauthorized` |
| `require_any_role` | None (see above) | `roles: Vec<Symbol>, account: Address` | `()` | `Unauthorized` |
| `require_all_roles` | None (see above) | `roles: Vec<Symbol>, account: Address` | `()` | `Unauthorized` |

"Role admin account" means the single `Address` stored in `RoleAdmin(role)`. See [Role-admin model](#role-admin-model).

Errors are returned as `AccessControlError` codes (see [Error codes](#error-codes)). A failed `require_auth()` is a host-level auth failure, not one of these codes.

## Role-admin model

Each role has two pieces of configuration:

| Config | Stored as | Meaning |
|--------|-----------|---------|
| Admin role | `RoleAdminRole(role)` → `Symbol` | The role that a caller must hold to be considered for managing `role`. |
| Admin account | `RoleAdmin(role)` → `Address` | The one account that actually authorizes grant, revoke, and config changes for `role`. |

Every mutating role-management call goes through `require_role_admin`, which checks, in order:

1. Both `RoleAdminRole(role)` and `RoleAdmin(role)` exist. Otherwise `RoleAdminRoleNotSet` (6) or `RoleAdminNotSet` (5).
2. The admin account signs the invocation (`admin.require_auth()`).
3. The admin account holds the admin role (`HasRole(admin_role, admin)`). Otherwise `Unauthorized` (1).

Holding the admin role is not enough on its own. Only the account in `RoleAdmin(role)` can act. Other holders of the admin role cannot grant or revoke `role`.

**Bootstrap.** `initialize(admin)` sets:

- `RoleAdminRole("admin") = "admin"`: the `admin` role administers itself.
- `RoleAdmin("admin") = admin`
- `HasRole("admin", admin) = true`

## Require-role helpers

`require_role`, `require_any_role`, and `require_all_roles` are membership assertions for cross-contract use. They return `()` when the check passes and panic with `Unauthorized` (1) when it does not.

- They do **not** call `require_auth()`. They only check whether `account` holds the role(s). A caller that trusts these checks must make sure `account` has authenticated the call (for example, by calling `account.require_auth()` itself) or the check proves nothing.
- A role that has never been configured is simply not held, so the check fails with `Unauthorized`.
- `require_any_role` with an empty `roles` vector always fails with `Unauthorized`.
- `require_all_roles` with an empty `roles` vector always succeeds, because there is nothing to check.

## Storage keys

| DataKey | Storage | Type | Written by | Description |
|---------|---------|------|------------|-------------|
| `HasRole(Symbol, Address)` | Persistent | `bool` | `initialize`, `grant_role` (set to `true`); `revoke_role`, `renounce_role` (removed) | Role membership. An absent entry means the account does not hold the role. |
| `RoleAdmin(Symbol)` | Instance | `Address` | `initialize`, `set_role_admin_account` | The admin account for a role. |
| `RoleAdminRole(Symbol)` | Instance | `Symbol` | `initialize`, `set_role_admin` | The admin role for a role. |

The contract does not extend TTLs on these entries. See [Known limitations](#known-limitations).

## Error codes

Codes are the `#[contracterror]` discriminants of `AccessControlError` in `src/lib.rs`.

| Code | Name | Description |
|------|------|-------------|
| 1 | `Unauthorized` | The caller or account does not hold the required role, or the admin account does not hold the admin role. |
| 2 | `InvalidRole` | The role is invalid (the empty symbol). |
| 3 | `RoleAlreadyGranted` | `grant_role` was called for an account that already holds the role. |
| 4 | `RoleNotGranted` | `revoke_role` or `renounce_role` was called for an account that does not hold the role. |
| 5 | `RoleAdminNotSet` | No admin account is configured for the role. |
| 6 | `RoleAdminRoleNotSet` | No admin role is configured for the role. |
| 7 | `NotInitialized` | Defined but not returned by any entrypoint in the current source. |
| 8 | `AlreadyInitialized` | `initialize` was called after the contract was already initialized. |

## Known limitations

These are current behaviors of the code. Treat them as open issues, not as intended design.

1. **`initialize` does not authenticate `admin`.** The first caller to `initialize` becomes the admin. If deployment and initialization are separate transactions, an attacker can front-run initialization. Check the admin immediately after deployment.
2. **Only the `admin` role can be configured.** `grant_role`, `set_role_admin`, and `set_role_admin_account` all need the role's existing admin config. No entrypoint creates that config for a new role, so `grant_role` for any role other than `admin` fails with `RoleAdminRoleNotSet`. The cross-contract test `cross_contract_grant_unconfigured_role_panics` in `tests/cross_contract_invocation_test.rs` asserts this behavior.
3. **`set_role_admin_account` does not check that the new account holds the admin role.** Setting an account that does not hold the admin role locks the role: `require_role_admin` can never pass again, and nothing can fix it. For `admin`, this locks the contract's admin management. Grant the admin role to the new account first.
4. **No last-admin guard.** `revoke_role` and `renounce_role` can remove the last holder of the admin role. Nothing can then grant or revoke any role.
5. **No TTL management.** The contract does not extend the TTL of persistent `HasRole` entries. An entry that expires is read as "not held", so a role can be lost silently. Callers and operators must keep these entries alive by other means.
6. **`require_*` helpers trust the `account` argument.** They do not authenticate it (see [Require-role helpers](#require-role-helpers)).

## Related

- [`ARCHITECTURE.md`](../../ARCHITECTURE.md): contract overview and storage reference.
- [`README.md`](../../README.md): contract table.
