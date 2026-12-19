use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    SelfDispute = 3,
    InvalidArbiter = 4,
    InvalidAmount = 5,
    AmountOverflow = 6,
    ReasonTooLong = 7,
    IdOverflow = 8,
    DisputeNotFound = 9,
    UnauthorizedArbiter = 10,
    InvalidStateTransition = 11,
    UnauthorizedClaimant = 12,
    UnauthorizedAdmin = 13,
}
