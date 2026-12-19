#![no_std]

pub use compliance_errors::ComplianceError;
pub use invoice_errors::InvoiceError;
pub use treasury::TreasuryError;
pub use workflow_errors::WorkflowError;
pub use event_emitter::EventEmitterError;

/// Unified error type spanning all COMEBACKHERE contracts.
///
/// Integration clients and cross-contract tests can import this single type
/// and handle errors from any contract with one `match` arm.
///
/// This crate must never be a dependency of a contract crate itself (only of
/// off-chain clients and cross-contract test fixtures) - see the
/// settlement-workflow link failure this repo hit from exactly that mistake.
/// `protocol-errors` exists to sit outside the on-chain dependency graph, not
/// inside it, and that stays true even once this crate depends on nothing but
/// the five error enums themselves.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ProtocolError {
    Invoice(InvoiceError),
    Treasury(TreasuryError),
    Compliance(ComplianceError),
    EventEmitter(EventEmitterError),
    Workflow(WorkflowError),
}

impl From<InvoiceError> for ProtocolError {
    fn from(e: InvoiceError) -> Self {
        ProtocolError::Invoice(e)
    }
}

impl From<TreasuryError> for ProtocolError {
    fn from(e: TreasuryError) -> Self {
        ProtocolError::Treasury(e)
    }
}

impl From<ComplianceError> for ProtocolError {
    fn from(e: ComplianceError) -> Self {
        ProtocolError::Compliance(e)
    }
}

impl From<EventEmitterError> for ProtocolError {
    fn from(e: EventEmitterError) -> Self {
        ProtocolError::EventEmitter(e)
    }
}

impl From<WorkflowError> for ProtocolError {
    fn from(e: WorkflowError) -> Self {
        ProtocolError::Workflow(e)
    }
}

impl ProtocolError {
    /// Returns the originating contract name as a static string slice.
    pub fn contract_name(&self) -> &'static str {
        match self {
            ProtocolError::Invoice(_) => "invoice",
            ProtocolError::Treasury(_) => "treasury",
            ProtocolError::Compliance(_) => "compliance",
            ProtocolError::EventEmitter(_) => "event-emitter",
            ProtocolError::Workflow(_) => "settlement-workflow",
        }
    }

    /// Returns a short, user-facing description of the error.
    pub fn description(&self) -> &'static str {
        match self {
            ProtocolError::Invoice(e) => invoice_description(*e),
            ProtocolError::Treasury(e) => treasury_description(*e),
            ProtocolError::Compliance(e) => compliance_description(*e),
            ProtocolError::EventEmitter(e) => event_emitter_description(*e),
            ProtocolError::Workflow(e) => workflow_description(*e),
        }
    }
}

impl core::fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.description())
    }
}

// Exhaustive matches: adding a variant without a description fails to compile.
// Invoice messages are owned by `invoice-errors` itself (#883), so they are
// defined once next to the enum rather than duplicated here.
fn invoice_description(e: InvoiceError) -> &'static str {
    e.message()
}

fn treasury_description(e: TreasuryError) -> &'static str {
    use TreasuryError::*;
    match e {
        AlreadyInitialized => "The treasury contract is already initialized.",
        ZeroThreshold => "The signer threshold must be greater than zero.",
        SettlementNotFound => "Settlement not found.",
        AlreadyExecuted => "The settlement has already been executed.",
        ThresholdNotMet => "Not enough signer approvals yet.",
        ThresholdNotConfigured => "The signer threshold is not configured.",
        InvalidAmount => "The amount is invalid.",
        ContractPaused => "The treasury contract is paused.",
        Unauthorized => "Caller is not authorized for this action.",
        UnauthorizedSigner => "Caller is not an authorized signer.",
        InvalidTokenContract => "The token contract is invalid.",
        TokenNotAllowed => "This token is not allowed.",
        RotationNotFound => "Signer rotation not found.",
        RotationAlreadyExecuted => "The signer rotation has already been executed.",
        SettlementOnHold => "The settlement is on hold.",
        DisputeNotExpired => "The dispute window has not ended yet.",
        AlreadyOnHold => "The settlement is already on hold.",
        ThresholdUnreachable => "The threshold exceeds the available signer weight.",
        ComplianceCheckFailed => "The address failed the compliance check.",
        ArithmeticOverflow => "The calculation overflowed.",
        DisputeNotFound => "Dispute not found.",
        DisputeAlreadyResolved => "The dispute has already been resolved.",
        ResolutionDirectionMismatch => "The dispute resolution direction is invalid.",
        BatchTooLarge => "Too many items in one batch.",
        WeightOverflow => "The total signer weight is too large.",
        SettlementNotCancellable => "The settlement cannot be cancelled.",
        TtlNotElapsed => "The settlement has not expired yet.",
        AllowlistFull => "The allowlist is full.",
        NotOnHold => "The settlement is not on hold.",
        DestinationNotAllowed => "The destination address is not allowed.",
        InsufficientBalance => "Insufficient treasury balance.",
        NotPaused => "The treasury contract is not paused.",
        RotationProposalCooldown => "Please wait before proposing another signer rotation.",
        WorkflowNotRegisteredSigner => "The settlement workflow is not a registered signer.",
        WithdrawalLimitExceeded => "The withdrawal limit has been exceeded.",
        InvalidSplitRatio => "The dispute split ratio is invalid.",
        ForceCancelNotAllowed => "The settlement cannot be force-cancelled.",
        SignerChangeTooEarly => "The signer change delay has not elapsed yet.",
        SignerChangeNotFound => "Signer change not found.",
        SignerChangeAlreadyFinalised => "The signer change has already been finalised.",
        ExecutionDeadlineExceeded => "The settlement execution deadline has passed.",
        QuorumBreak => "Removing this signer would make the threshold unreachable.",
        TokenHasPendingSettlements => "The token still has pending settlements.",
        ApprovalNotFound => "The signer has not approved this settlement.",
        DuplicateVote => "The signer has already voted on this dispute.",
        NoPendingAdmin => "There is no pending admin transfer.",
        LabelTooLong => "The signer label is too long.",
        InvalidTimelockDelay => "The timelock delay is outside the allowed bounds.",
        DuplicateReferenceId => "This deposit reference id was already used recently.",
        TokenHasBalance => "The token still has depositor balances and cannot be removed.",
    }
}

fn compliance_description(e: ComplianceError) -> &'static str {
    use ComplianceError::*;
    match e {
        AlreadyInitialized => "The compliance contract is already initialized.",
        Unauthorized => "Caller is not authorized for this compliance action.",
        ContractPaused => "The compliance contract is paused.",
        BatchTooLarge => "Too many addresses in one compliance batch.",
        AddressIndexFull => "The compliance address index is full.",
        BulkOperationCooldown => "Bulk compliance operation cooldown has not elapsed.",
        UnexpectedSchemaVersion => "Unexpected compliance storage schema version.",
        OperatorCannotClearAdminBlock => "Operators cannot clear admin-placed blocks.",
        OperatorSetFull => "The compliance operator set is full.",
        InvalidJurisdictionCode => "The jurisdiction code is invalid.",
        NoPendingAdmin => "There is no pending admin transfer.",
        InvalidTierLimit => "The tier transaction limit is invalid.",
    }
}

fn workflow_description(e: WorkflowError) -> &'static str {
    e.message()
}

fn event_emitter_description(e: EventEmitterError) -> &'static str {
    use EventEmitterError::*;
    match e {
        AlreadyInitialized => "The event-emitter contract is already initialized.",
        Unauthorized => "Caller is not authorized for this event-emitter action.",
        InvalidAmount => "The emitted amount is invalid.",
        Underflow => "The settlement emitted amount would underflow.",
        AgentAlreadyGranted => "The settlement agent is already granted.",
        AgentNotGranted => "The settlement agent is not granted.",
    }
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_invoice_error() {
        let e = ProtocolError::from(InvoiceError::NotFound);
        assert_eq!(e, ProtocolError::Invoice(InvoiceError::NotFound));
        assert_eq!(e.contract_name(), "invoice");
    }

    #[test]
    fn from_treasury_error() {
        let e = ProtocolError::from(TreasuryError::SettlementNotFound);
        assert_eq!(
            e,
            ProtocolError::Treasury(TreasuryError::SettlementNotFound)
        );
        assert_eq!(e.contract_name(), "treasury");
    }

    #[test]
    fn from_compliance_error() {
        let e = ProtocolError::from(ComplianceError::AlreadyInitialized);
        assert_eq!(
            e,
            ProtocolError::Compliance(ComplianceError::AlreadyInitialized)
        );
        assert_eq!(e.contract_name(), "compliance");
    }

    #[test]
    fn from_workflow_error_and_display() {
        let e = ProtocolError::from(WorkflowError::Unauthorized);
        assert_eq!(e, ProtocolError::Workflow(WorkflowError::Unauthorized));
        assert_eq!(e.contract_name(), "settlement-workflow");
        assert_eq!(std::format!("{}", e), e.description());
    }

    #[test]
    fn into_coercion_from_invoice() {
        let e: ProtocolError = InvoiceError::Unauthorized.into();
        assert_eq!(e, ProtocolError::Invoice(InvoiceError::Unauthorized));
    }

    #[test]
    fn into_coercion_from_treasury() {
        let e: ProtocolError = TreasuryError::ThresholdNotMet.into();
        assert_eq!(e, ProtocolError::Treasury(TreasuryError::ThresholdNotMet));
    }

    #[test]
    fn question_mark_operator() {
        fn fallible_invoice() -> Result<(), ProtocolError> {
            Err(InvoiceError::Expired)?
        }
        fn fallible_treasury() -> Result<(), ProtocolError> {
            Err(TreasuryError::UnauthorizedSigner)?
        }
        assert_eq!(
            fallible_invoice().unwrap_err(),
            ProtocolError::Invoice(InvoiceError::Expired)
        );
        assert_eq!(
            fallible_treasury().unwrap_err(),
            ProtocolError::Treasury(TreasuryError::UnauthorizedSigner)
        );
    }
}
