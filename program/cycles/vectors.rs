// Shared by the host and the guests: the inputs the guests check.
#[derive(borsh::BorshSerialize, borsh::BorshDeserialize)]
pub struct Vectors {
    pub address: String,
    pub message: Vec<u8>,
    pub signature: zxmr_monero::message::MessageSignature,
    pub tx: zxmr_monero::tx::TxEvidence,
    pub tx_hash: zxmr_monero::Hash,
    pub proof_message: zxmr_monero::Hash,
    pub paid_to: zxmr_monero::keys::Address,
    pub sent: zxmr_monero::payment::OutputProof,
    pub change_to: zxmr_monero::keys::Address,
    pub received: zxmr_monero::payment::OutputProof,
    pub one_time_key: zxmr_monero::Hash,
    pub key_image: zxmr_monero::Hash,
    pub key_image_proof: zxmr_monero::key_image::KeyImageProof,
    pub inclusion: zxmr_monero::block::InclusionProof,
    pub scalar: [u8; 32],
    pub kilobyte: Vec<u8>,
}
