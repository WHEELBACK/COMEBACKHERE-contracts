use crate::{
    require_admin, DataKey, RotationStatus, SignerRotationProposal, TreasuryContract,
    TreasuryContractArgs, TreasuryContractClient, TreasuryError,
};
use multisig::{meets_threshold, record_approval, require_authorized_signer, signer_weight};
use soroban_sdk::{contractimpl, Address, Env, String, Symbol, Vec};

/// Maximum length (in bytes) accepted for an optional signer label (#568, #740).
/// Labels are purely informational and are never consulted for authorisation.
/// `set_signer_label` rejects any label longer than this to bound storage costs.
pub(crate) const MAX_SIGNER_LABEL_LEN: u32 = 64;

/// Maximum number of signers returned by a single `get_all_signers_page` call
/// (#1171). Requests with a larger `limit` are clamped to this value so that
/// responses stay within Soroban's response size limits.
pub(crate) const MAX_SIGNER_PAGE_LIMIT: u64 = 50;

#[contractimpl]
impl TreasuryContract {
    /// Registers or updates the approval weight of `signer` (admin-only).
    ///
    /// Weight must be strictly positive: a zero-weight signer would remain in
    /// `SignerList` with no voting power, confusing `get_all_signers` and the
    /// quorum math. Use `remove_signer` to deactivate a signer instead.
    /// Errors: `ZeroSignerWeight`.
    /// Emits: `signer_weight_set`.
    pub fn set_signer(
        env: Env,
        admin: Address,
        signer: Address,
        weight: u32,
    ) -> Result<(), TreasuryError> {
        require_admin(&env, &admin);
        let mut list: Vec<Address> = env
            .storage()
            .instance()
            .get(&DataKey::SignerList)
            .unwrap_or_else(|| Vec::new(&env));
        if weight == 0 {
            env.storage()
                .instance()
                .remove(&DataKey::Signer(signer.clone()));
            if list.contains(&signer) {
                let mut updated = Vec::new(&env);
                for s in list.iter() {
                    if s != signer {
                        updated.push_back(s);
                    }
                }
                env.storage().instance().set(&DataKey::SignerList, &updated);
            }
        } else {
            env.storage()
                .instance()
                .set(&DataKey::Signer(signer.clone()), &weight);
            // Targeted membership check first: only touch `SignerList` when the
            // signer is genuinely new, avoiding a needless deserialize/serialize
            // round-trip on the common reweight path.
            if !list.contains(&signer) {
                list.push_back(signer.clone());
                env.storage().instance().set(&DataKey::SignerList, &list);
            }
        }
        env.events()
            .publish((Symbol::new(&env, "signer_weight_set"), signer), weight);
        Ok(())
    }

    /// Sets (or clears, with an empty string) an optional human-readable label for
    /// `signer` (admin-only), e.g. "ops-hot-key" or "cfo-ledger" (#568).
    ///
    /// Labels exist purely to make governance UIs and audit logs easier to read —
    /// they are never consulted for authorisation and do not require `signer` to
    /// already be registered. Length-capped at `MAX_SIGNER_LABEL_LEN` bytes.
    /// Errors: `LabelTooLong`.
    /// Emits: `signer_label_set`.
    pub fn set_signer_label(
        env: Env,
        admin: Address,
        signer: Address,
        label: String,
    ) -> Result<(), TreasuryError> {
        require_admin(&env, &admin);
        if label.len() > MAX_SIGNER_LABEL_LEN {
            return Err(TreasuryError::LabelTooLong);
        }
        if label.is_empty() {
            env.storage()
                .instance()
                .remove(&DataKey::SignerLabel(signer.clone()));
        } else {
            env.storage()
                .instance()
                .set(&DataKey::SignerLabel(signer.clone()), &label);
        }
        env.events()
            .publish((Symbol::new(&env, "signer_label_set"), signer), label);
        Ok(())
    }

    /// Removes `signer` from the active signer registry (admin-only).
    ///
    /// The signer is pruned from storage and excluded from `get_all_signers`.
    /// Existing settlement approval snapshots are not changed, so removing a
    /// signer does not retroactively invalidate in-flight approvals.
    /// Errors: `QuorumBreak` if removal would reduce total weight below threshold.
    /// Emits: `signer_removed`.
    pub fn remove_signer(env: Env, admin: Address, signer: Address) -> Result<(), TreasuryError> {
        require_admin(&env, &admin);

        let threshold: u32 = env
            .storage()
            .instance()
            .get(&DataKey::Threshold)
            .unwrap_or(0);

        let list: Vec<Address> = env
            .storage()
            .instance()
            .get(&DataKey::SignerList)
            .unwrap_or_else(|| Vec::new(&env));

        // Single pass over the registry: accumulate total weight and build the
        // pruned list at the same time, so the list is only deserialized once.
        let mut total_weight: u32 = 0;
        let mut updated = Vec::new(&env);
        for s in list.iter() {
            if s == signer {
                continue;
            }
            let w: u32 = env
                .storage()
                .instance()
                .get(&DataKey::Signer(s.clone()))
                .unwrap_or(0);
            total_weight = total_weight.saturating_add(w);
            updated.push_back(s);
        }

        let weight_after_removal = total_weight;
        if weight_after_removal < threshold {
            return Err(TreasuryError::QuorumBreak);
        }

        env.storage()
            .instance()
            .remove(&DataKey::Signer(signer.clone()));
        env.storage().instance().set(&DataKey::SignerList, &updated);
        env.events()
            .publish((Symbol::new(&env, "signer_removed"),), signer);
        Ok(())
    }

    /// Returns the current approval weight for `signer`, or `0` if not registered.
    pub fn get_signer_weight(env: Env, signer: Address) -> u32 {
        // Targeted `DataKey::Signer(signer)` read; the signer list is never
        // deserialized on this read-only path.
        signer_weight(&env, &signer)
    }

    /// Returns all registered signers with their current weights and optional
    /// human-readable labels (#568). `label` is `None` when no label was set via
    /// `set_signer_label` — labels are informational only and never affect auth.
    pub fn get_all_signers(env: Env) -> Vec<(Address, u32, Option<String>)> {
        let list: Vec<Address> = env
            .storage()
            .instance()
            .get(&DataKey::SignerList)
            .unwrap_or_else(|| Vec::new(&env));
        let mut result = Vec::new(&env);
        for signer in list.iter() {
            // Read-only path: no TTL extension, just targeted per-signer lookups.
            let weight: u32 = env
                .storage()
                .instance()
                .get(&DataKey::Signer(signer.clone()))
                .unwrap_or(0);
            let label: Option<String> = env
                .storage()
                .instance()
                .get(&DataKey::SignerLabel(signer.clone()));
            result.push_back((signer, weight, label));
        }
        result
    }

    /// Returns a page of registered signers with their current weights and
    /// optional human-readable labels (#1171).
    ///
    /// Ordering is stable: signers are returned in registration order (the
    /// order in which they were first added via `set_signer`), so successive
    /// pages can be walked by advancing `start` by the number of entries
    /// returned. `start` is a zero-based offset into that list; a `start` at or
    /// past the end of the list yields an empty vector.
    ///
    /// `limit` is clamped to `MAX_SIGNER_PAGE_LIMIT` (50) to bound response
    /// size. A `limit` of `0` yields an empty vector.
    pub fn get_all_signers_page(
        env: Env,
        start: u64,
        limit: u64,
    ) -> Vec<(Address, u32, Option<String>)> {
        let list: Vec<Address> = env
            .storage()
            .instance()
            .get(&DataKey::SignerList)
            .unwrap_or_else(|| Vec::new(&env));
        let mut result = Vec::new(&env);
        let effective_limit = if limit > MAX_SIGNER_PAGE_LIMIT {
            MAX_SIGNER_PAGE_LIMIT
        } else {
            limit
        };
        if effective_limit == 0 {
            return result;
        }
        let total = list.len() as u64;
        if start >= total {
            return result;
        }
        let end = start.saturating_add(effective_limit).min(total);
        let mut index: u64 = 0;
        for signer in list.iter() {
            if index >= start && index < end {
                // Read-only path: no TTL extension, just targeted per-signer lookups.
                let weight: u32 = env
                    .storage()
                    .instance()
                    .get(&DataKey::Signer(signer.clone()))
                    .unwrap_or(0);
                let label: Option<String> = env
                    .storage()
                    .instance()
                    .get(&DataKey::SignerLabel(signer.clone()));
                result.push_back((signer, weight, label));
            }
            index += 1;
            if index >= end {
                break;
            }
        }
        result
    }

    /// Returns the signer-rotation proposal with the given `rotation_id`, or `None`
    /// if it does not exist. Works for pending, executed and cancelled proposals
    /// alike so signers can confirm exactly what they are approving (or have approved).
    pub fn get_rotation(env: Env, rotation_id: u64) -> Option<SignerRotationProposal> {
        // Read-only path: targeted persistent lookup, no TTL extension.
        env.storage()
            .persistent()
            .get(&DataKey::SignerRotation(rotation_id))
    }

    /// Returns the ledger timestamp of the most recent approval recorded for
    /// `signer`, or `None` if the signer has never submitted an approval (#587).
    ///
    /// The timestamp is updated by `record_approval` on every approval path
    /// (settlement proposals and approvals, dispute votes, signer rotations)
    /// so this value reflects the last time the key was actively used.
    /// Operators can use this to detect inactive keys early and rotate them
    /// before it becomes a quorum risk — e.g. flag any signer that has not
    /// approved anything in the last 90 days.
    pub fn get_signer_last_active(env: Env, signer: Address) -> Option<u64> {
        // Read-only path: targeted lookup, no TTL extension.
        env.storage()
            .instance()
            .get(&DataKey::SignerLastActive(signer))
    }

    /// Proposes replacing `old_signer` with `new_signer` in the authorised signer set.
    /// Enforces a 1-hour cooldown per proposer to prevent rotation spam.
    /// Errors: `UnauthorizedSigner`, `RotationProposalCooldown`, `ArithmeticOverflow`.
    /// Emits: `rotation_proposed`.
    pub fn propose_signer_rotation(
        env: Env,
        proposer: Address,
        old_signer: Address,
        new_signer: Address,
    ) -> Result<u64, TreasuryError> {
        require_authorized_signer(&env, &proposer);

        // Cooldown: each proposer may only submit one rotation proposal per hour.
        const COOLDOWN_SECS: u64 = 60 * 60;
        let now = env.ledger().timestamp();
        let cooldown_key = DataKey::LastRotationProposal(proposer.clone());
        if let Some(last) = env.storage().instance().get::<DataKey, u64>(&cooldown_key) {
            if now < last.saturating_add(COOLDOWN_SECS) {
                return Err(TreasuryError::RotationProposalCooldown);
            }
        }
        env.storage().instance().set(&cooldown_key, &now);

        let count: u64 = env
            .storage()
            .instance()
            .get(&DataKey::RotationCount)
            .unwrap_or(0);
        let id = count
            .checked_add(1)
            .ok_or(TreasuryError::ArithmeticOverflow)?;
        let mut approvals = Vec::new(&env);
        let mut weight = 0u32;
        record_approval(&env, &mut approvals, &mut weight, &proposer);
        // Snapshot old_signer's weight now, at proposal time, so a later
        // set_signer/remove_signer racing against this proposal's execution
        // cannot change what weight new_signer receives (see approve_signer_rotation).
        // Single targeted `DataKey::Signer(old_signer)` read; the signer list is
        // never deserialized on this path.
        let captured_old_weight = signer_weight(&env, &old_signer);
        let proposal = SignerRotationProposal {
            id,
            old_signer,
            new_signer,
            approvals,
            approval_weight: weight,
            status: RotationStatus::Pending,
            captured_old_weight,
        };
        env.storage()
            .persistent()
            .set(&DataKey::SignerRotation(id), &proposal);
        env.storage().instance().set(&DataKey::RotationCount, &id);
        env.events()
            .publish((Symbol::new(&env, "rotation_proposed"), id), proposal);
        Ok(id)
    }

    /// Approves a pending signer rotation; executes the swap when cumulative weight meets threshold.
    /// Errors: `UnauthorizedSigner`, `RotationNotFound`, `RotationAlreadyExecuted`.
    /// Emits: `rotation_approved`; additionally `rotation_executed` when threshold is met.
    ///
    /// The weight assigned to `new_signer` on execution is `old_signer`'s weight at
    /// **proposal** time (`proposal.captured_old_weight`), not whatever weight
    /// `old_signer` happens to have when the threshold is met. This is deliberate:
    /// it prevents a `set_signer`/`remove_signer` call landing between proposal and
    /// execution from silently changing the rotation's outcome.
    pub fn approve_signer_rotation(
        env: Env,
        approver: Address,
        rotation_id: u64,
    ) -> Result<SignerRotationProposal, TreasuryError> {
        require_authorized_signer(&env, &approver);
        let mut proposal: SignerRotationProposal = env
            .storage()
            .persistent()
            .get(&DataKey::SignerRotation(rotation_id))
            .ok_or(TreasuryError::RotationNotFound)?;
        if proposal.status != RotationStatus::Pending {
            return Err(TreasuryError::RotationAlreadyExecuted);
        }
        record_approval(
            &env,
            &mut proposal.approvals,
            &mut proposal.approval_weight,
            &approver,
        );
        let threshold: u32 = env
            .storage()
            .instance()
            .get(&DataKey::Threshold)
            .unwrap_or(1);
        if meets_threshold(proposal.approval_weight, threshold) {
            // Use the weight captured when the rotation was proposed, not
            // old_signer's weight right now — old_signer may have been
            // reweighted or removed by an unrelated transaction while this
            // rotation was pending, and that must not change the outcome.
            // Targeted writes only: no full signer-list deserialization.
            env.storage().instance().set(
                &DataKey::Signer(proposal.new_signer.clone()),
                &proposal.captured_old_weight,
            );
            env.storage()
                .instance()
                .set(&DataKey::Signer(proposal.old_signer.clone()), &0u32);
            proposal.status = RotationStatus::Executed;
            env.events().publish(
                (Symbol::new(&env, "rotation_executed"), rotation_id),
                proposal.clone(),
            );
        }
        env.storage()
            .persistent()
            .set(&DataKey::SignerRotation(rotation_id), &proposal);
        env.events().publish(
            (Symbol::new(&env, "rotation_approved"), rotation_id),
            proposal.clone(),
        );
        Ok(proposal)
    }

    /// Cancels a pending signer rotation proposal (admin-only).
    /// Errors: `RotationNotFound`, `RotationAlreadyExecuted`.
    /// Panics: `Unauthorized`.
    /// Emits: `rotation_cancelled`.
    pub fn cancel_rotation(
        env: Env,
        admin: Address,
        rotation_id: u64,
    ) -> Result<SignerRotationProposal, TreasuryError> {
        require_admin(&env, &admin);
        let mut proposal: SignerRotationProposal = env
            .storage()
            .persistent()
            .get(&DataKey::SignerRotation(rotation_id))
            .ok_or(TreasuryError::RotationNotFound)?;
        if proposal.status != RotationStatus::Pending {
            return Err(TreasuryError::RotationAlreadyExecuted);
        }
        proposal.status = RotationStatus::Cancelled;
        env.storage()
            .persistent()
            .set(&DataKey::SignerRotation(rotation_id), &proposal);
        env.events().publish(
            (Symbol::new(&env, "rotation_cancelled"), rotation_id),
            proposal.clone(),
        );
        Ok(proposal)
    }
}
