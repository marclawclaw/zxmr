// Shared by the host and the guests: the inputs the guests check.

/// One instruction to time, from the state just before it: the head and the
/// records it uses (as a client's dry run finds them), its caller and time,
/// and the instruction (all borsh).
#[derive(borsh::BorshSerialize, borsh::BorshDeserialize)]
pub struct Step {
    pub name: String,
    /// 0: a bridge instruction (`zxmr_core::Instruction`); 1: a header for the
    /// attestation (`(header, tx_root, tx_count)`); 2: a fork for it to prune
    /// (`Vec<Hash>`).
    pub kind: u8,
    /// The bridge's head (kind 0) or the attestation's (1, 2).
    pub head: Vec<u8>,
    pub claims: Vec<(Vec<u8>, Option<Vec<u8>>)>,
    /// For a bridge instruction that reads the attestation: its head and the
    /// records the run reads.
    pub attestation: Option<(Vec<u8>, Vec<(Vec<u8>, Option<Vec<u8>>)>)>,
    pub caller: [u8; 32],
    pub now: u64,
    pub instruction: Vec<u8>,
}
#[derive(borsh::BorshSerialize, borsh::BorshDeserialize)]
pub struct Vectors {
    pub address: String,
    pub message: Vec<u8>,
    pub signature: monero_lightclient::message::MessageSignature,
    pub tx: monero_lightclient::tx::TxEvidence,
    pub tx_hash: monero_lightclient::Hash,
    pub proof_message: monero_lightclient::Hash,
    pub paid_to: monero_lightclient::keys::Address,
    pub sent: monero_lightclient::payment::OutputProof,
    pub change_to: monero_lightclient::keys::Address,
    pub received: monero_lightclient::payment::OutputProof,
    pub one_time_key: monero_lightclient::Hash,
    pub key_image: monero_lightclient::Hash,
    pub key_image_proof: monero_lightclient::key_image::KeyImageProof,
    pub inclusion: monero_lightclient::block::InclusionProof,
    pub scalar: [u8; 32],
    pub kilobyte: Vec<u8>,
}
