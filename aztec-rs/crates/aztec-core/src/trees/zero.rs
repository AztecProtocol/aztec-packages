//! The hash flavours of the world-state trees, with their empty subtrees' hashes as constants: a
//! guest would otherwise spend a permutation per level and flavour computing them.
//!
//! With the `pq1fr` feature the note hash, nullifier, public data and L1-to-L2 message trees hash
//! with pq1-fr ([`super::zero_pq1fr`]); [`MERKLE`], the archive's, stays Poseidon2.

use aztec_crypto::Fr;

use super::Flavour;
use crate::constants::DOM_SEP__MERKLE_HASH;
#[cfg(not(feature = "pq1fr"))]
use crate::constants::{DOM_SEP__NULLIFIER_MERKLE, DOM_SEP__PUBLIC_DATA_MERKLE};

/// The archive tree's nodes, and without the `pq1fr` feature the note hash and L1-to-L2 message
/// trees'.
pub const MERKLE: Flavour = Flavour::poseidon2(DOM_SEP__MERKLE_HASH, &MERKLE_ZEROS);

/// The note hash tree's nodes.
#[cfg(not(feature = "pq1fr"))]
pub const NOTE_HASH: Flavour = MERKLE;
/// The L1-to-L2 message tree's nodes.
#[cfg(not(feature = "pq1fr"))]
pub const L1_TO_L2: Flavour = MERKLE;
/// The nullifier tree's nodes.
#[cfg(not(feature = "pq1fr"))]
pub const NULLIFIER: Flavour = Flavour::poseidon2(DOM_SEP__NULLIFIER_MERKLE, &NULLIFIER_ZEROS);
/// The public data tree's nodes.
#[cfg(not(feature = "pq1fr"))]
pub const PUBLIC_DATA: Flavour =
    Flavour::poseidon2(DOM_SEP__PUBLIC_DATA_MERKLE, &PUBLIC_DATA_ZEROS);

#[cfg(feature = "pq1fr")]
pub use super::zero_pq1fr::{L1_TO_L2, NOTE_HASH, NULLIFIER, PUBLIC_DATA, VALIDATED_CLASS};

const fn fr(limbs: [u64; 4]) -> Fr {
    Fr::from_canonical_limbs_const(limbs)
}

#[rustfmt::skip]
static MERKLE_ZEROS: [Fr; 43] = [
    fr([0x0000000000000000, 0x0000000000000000, 0x0000000000000000, 0x0000000000000000]),
    fr([0x28a51343a0094eeb, 0xa9fefb4eb1b4c6c3, 0x6f686e9c8fb45501, 0x19f1a0c09db4cd02]),
    fr([0xecd0919fed432e7d, 0xd090fe4b907f631e, 0xe6ee1c2456eb7114, 0x14e4b977b2203b70]),
    fr([0x53c1c4ac21b7a037, 0x1c569ff5cb0098a8, 0x8b739b7c9ad87a56, 0x30105bad22ddcc50]),
    fr([0xd895956d318422da, 0x890f184efe300eba, 0xdc74ca773502c59b, 0x1e20ad4181460cbf]),
    fr([0x41f7bf1755400249, 0x799ee17e109c77f4, 0xab8a3be58704509c, 0x1434e6e2d5db1053]),
    fr([0x6774ea33ae29dc7f, 0xc0648dfa4096b61b, 0xeaab49b9b5dcbade, 0x119f56a2e8423a7f]),
    fr([0xf0b5c2412341287f, 0x8a6c57d21385c249, 0xfced9dfb2a8e37cd, 0x221cf368938c74e4]),
    fr([0x15c7d8d1ec154116, 0x80576dca42b66c92, 0x19fce2a7e02ddcf3, 0x2c5214dfc4d70d26]),
    fr([0x3b4ec1c6de1d6bb8, 0xbb27d7618c7ff88b, 0x0c169f5daeb60aed, 0x13abc9bba431e693]),
    fr([0xd07c524bd30ee88f, 0x3ad48e2f11b8202f, 0x15c9b09a227c7e8d, 0x0d04c63f36bd1682]),
    fr([0x41e933b1b2a6d8ad, 0x518c26059f0a2ef0, 0x31ed947050258333, 0x042c72d0ca208f06]),
    fr([0x8289d0e67b2ee5da, 0x99c088a3b48a740d, 0x1fab782680421cdd, 0x00c21235cdc5d424]),
    fr([0xa83828ddc6a22bb9, 0xe50664b6ca1dd766, 0x321c47a8a2a25283, 0x1077e8e59029b12e]),
    fr([0xa3c08e4eb9a6f604, 0xddea8924becad6e9, 0xda53df52c290eda3, 0x15b7bb46f75a6826]),
    fr([0xc915a478cbc8f122, 0xff7a0c972a909dcb, 0xe55706add0701d0e, 0x0f092097aaee3e41]),
    fr([0x4ba0b8839889d27c, 0xa8e92274da5e6d32, 0x3d98aabae3092bef, 0x2cf33c7d57e1ff8f]),
    fr([0x1da9ecc7a96bc7b7, 0x4877833efbb8c709, 0x3d768cb6e14bc546, 0x137e350aaf8bab89]),
    fr([0x9f86b805e5a89e13, 0xd9e68416286a904d, 0x7b8c96b5fb20e90b, 0x016505cc51b09b25]),
    fr([0xf2a459565057978a, 0x21aad04e3276fc90, 0x5bad89c59765d094, 0x04d6e1009a70843f]),
    fr([0xd61e4f0bf670a580, 0xd078221f09d26a27, 0x45949f4d6d4faec9, 0x093a8215cd7e725a]),
    fr([0x08762b544fa17357, 0x7d7ea42f0132d247, 0x72d2c355fac161d1, 0x1704545cd66b0aa1]),
    fr([0xb7e67cafbbd0325c, 0x1def268d702b9256, 0xbde50d4422c3e0c8, 0x2db6ed73abe6fc42]),
    fr([0x784a4347f9eb6644, 0x54517465c469017e, 0x754d297edc2a3617, 0x21868e4f8cdcbcb9]),
    fr([0x43c221a3ef0f0aed, 0x5ef90c31ece8f0c5, 0x979da8ddbb58789f, 0x1adbb821ee5346b1]),
    fr([0x7f33805aee179d90, 0x8d8f01924ad84060, 0x3a625831ce1df1aa, 0x2058aa06a8e23bc5]),
    fr([0x4368901cee52c85e, 0x8bb19a71fcea0ff3, 0x617c837e49555e32, 0x1002be9f0852a234]),
    fr([0x2d91d54c280f1aa0, 0x1d13fd0e4cc7adf7, 0x61e45d817289ab22, 0x2b238a0d25b834a0]),
    fr([0x4a4b028dc65208d1, 0x59f54a5451e5b70d, 0x26097e297b422ffb, 0x15fada375c113bd5]),
    fr([0x87875ead0c5aca3c, 0xac7429d7d833c51d, 0xb4e148d971c0eae9, 0x2aad701e57c7069c]),
    fr([0x6c79e55284df9d6b, 0xb7d537b967ee1565, 0x40c95fc6724d67b4, 0x2403f18ba27f090c]),
    fr([0xe4dde966cb4e53ad, 0xdf35bae99793ea99, 0xfb14cad19114bad8, 0x13404ebc0eed291f]),
    fr([0x71b1f390f4946844, 0xbd1b900650328940, 0x9aafbe7130eda035, 0x006a1008132293c1]),
    fr([0xc1526a05f16f2005, 0xc8e390be6e1fff8d, 0x57a8583acef6fadb, 0x03ff3b6c066342b6]),
    fr([0x347277f6e4b0f9da, 0xc79a6a94edf097d5, 0x6fe57d58d15931cd, 0x294aa2b063a035c2]),
    fr([0x8728feb923d90757, 0x0c51a0692b760eb4, 0x7acd16345a8c1bb5, 0x0aced6fe68143f4c]),
    fr([0xf278983c64c11f7a, 0x0af0bff3ea0d43e8, 0xb56d6b3f607cbc9c, 0x0fef6d80d31109dd]),
    fr([0xcc09e53ea7406520, 0x57f269293217c86c, 0x5412ba94686b56e5, 0x0fb1190957c4847e]),
    fr([0x241da9da7472bf6d, 0xd0d406764b321d15, 0xdef01e317fa0aef1, 0x2cd78d5270883d39]),
    fr([0x7573c6b48b45f056, 0x643b84a3fa1fe430, 0xe24f9ce4bee10b41, 0x1488a5903b335b86]),
    fr([0xdce4732012bacb2f, 0x3f9570a85b0c3d27, 0x03e023e84aed1ee5, 0x1f50c6ba9ab4231d]),
    fr([0x80f34bbc70a32d53, 0x7d3fa13244234a32, 0x0b64b63f763d4ec3, 0x08c286d5f8584ac2]),
    fr([0x848663559202e4c6, 0x8ef2409a3731da8e, 0x700b4a43d3f52bb8, 0x2590f2aab19dd791]),
];

#[rustfmt::skip]
#[cfg_attr(feature = "pq1fr", allow(dead_code))]
static NULLIFIER_ZEROS: [Fr; 43] = [
    fr([0x0000000000000000, 0x0000000000000000, 0x0000000000000000, 0x0000000000000000]),
    fr([0xa0216fb537fb37d9, 0xae6156a9846a5598, 0x4da0851d0f9b631f, 0x19b8970c3845d224]),
    fr([0x6a4a17d42c31f776, 0x355ec77b582acf92, 0x0cb333a4f5ca28a3, 0x1fca8e5d48b8e1a7]),
    fr([0x2efd1fdfdfeeaad0, 0x801db442dbd439ff, 0x78d135aab2560fb2, 0x218d6b91b3a210e8]),
    fr([0x7c6568095b41fccc, 0x0a7d4a0ef1168521, 0x94d02c0b719a75e5, 0x0b926aa38fc854f0]),
    fr([0xcb3ff368b3868abd, 0xe1f82f740d57ab0e, 0x2b1eb2b042e466fd, 0x09c18d449a07bd07]),
    fr([0x5b96e97269f0e461, 0xc576adc978e55de2, 0x897bb202971954b6, 0x09166b559c0f096e]),
    fr([0x03d18a18e70fb695, 0x9bf7e0122df42718, 0x06f2e2167f81eaa2, 0x07a6e7b9c3db41d5]),
    fr([0xa6a696caf2a17e21, 0x8ce133e2ab4d2705, 0xf293419113070aae, 0x2e5d15ff444e6868]),
    fr([0xca6952caad6e21f1, 0xaebf7db6fe97b6bc, 0x6ea87b4b892a2342, 0x069ffeb74002e1b6]),
    fr([0x712c15ee44806960, 0x9173ca583987359c, 0x6f6c088fcc7b2e28, 0x2842a7e5a723d69a]),
    fr([0x6d7c250ffc3544bf, 0xa205a7fd71e00209, 0x15ab5a89956f9743, 0x2bc8d89815dcd022]),
    fr([0xc96022f90dcf7432, 0x083ff9011b9c3884, 0x2bb83367eead0282, 0x01d2012039a4d949]),
    fr([0x72a288ae1bc374af, 0x9b83d5d3b856937f, 0x32de3439ce9789f5, 0x1778f17c8e296c49]),
    fr([0xaa51f907c85e84a7, 0x84fb2edc4f356630, 0x4900d8fd66177a09, 0x095c78afebf8964a]),
    fr([0x80986b5bef657f6d, 0xb048b5d9c53059df, 0x7051610d6ab46dd6, 0x046adaf8a40ea888]),
    fr([0x7f9d227feae35f6c, 0x4864e5a55bcaeb25, 0x335c8fd61dc42601, 0x1e11d1859ad659a0]),
    fr([0xf829646a54bd5fea, 0x39359e072cc46059, 0xfd886a178fb8a68f, 0x0d5672a31f96065c]),
    fr([0x9442e79544ed1fea, 0x2c6cb232f63f1f40, 0x7cf08f9f2586b935, 0x002d4f87866c996c]),
    fr([0xcfee32c7a1b65478, 0x1eede6254d8456d4, 0xaf8db1a19c5b2922, 0x1ae0d30f052aa078]),
    fr([0x5362c1f3ecf48196, 0x9af029da4d2e6124, 0xa530083104d13fea, 0x1081707dd8a7f5c1]),
    fr([0x3bf43e362fd9ba1f, 0xd002a68bf0e1d765, 0x59bb22b05652d09f, 0x15e1c98c82aa0a32]),
    fr([0xf8a19b8bdc93fdf7, 0x5e2d37a2831fc024, 0x7de9875b118e512b, 0x27f95c7a4ac6c88c]),
    fr([0x0b50c4ed838a674b, 0x9427a26ac0cd46ac, 0x6d7a85046a677f6d, 0x2554df241c43f2f7]),
    fr([0xffee73f6cc80aa50, 0x3658f69efea5a667, 0x8049e52b6adfde39, 0x2f195708750d4409]),
    fr([0xf70a296aef62ecdc, 0xf48daae9bf84cf17, 0x93ac0b9772051418, 0x0b7a6d34dcaea7f0]),
    fr([0xfd448c49a19f8224, 0x8780027696d7768e, 0xf3b3afb2d217a9b8, 0x1b653bd3cc2dfcf3]),
    fr([0x178cc1495f7f75f5, 0x3d552a4137be5614, 0xcb96a8b534dd71ef, 0x2df1dcfeb9b7af5d]),
    fr([0x7d151ae390381ece, 0x147fdfaf87315d52, 0x78f5de7801c132c4, 0x0f0331f8536e68b2]),
    fr([0x2e1ac739039330b6, 0x282a3637cbd0ee79, 0x2eba885efe4ce645, 0x2f2d601c41f42988]),
    fr([0x80822b9553744dee, 0x71f4565bfb058d26, 0x9fe22dd4ec75c466, 0x0d516d0b39971ef1]),
    fr([0x3492b49fc8ee9b0b, 0x72294602c0f3e4fe, 0x20d1c673958d5929, 0x2f2b3594d5c121e6]),
    fr([0x8b2ce9870443cb08, 0x54891fa521cf64dc, 0xffd8faa23855178b, 0x16d9a5f4522dfbf3]),
    fr([0xf20105b6f12f207e, 0x110f1892ef8c95cb, 0x6713782a6b65b972, 0x248a6f54e4dc5bd7]),
    fr([0xaffb0d7c8db16dd9, 0xa4fd3a8b214095ed, 0x951bcc67ba6181d9, 0x08b23d0504724cba]),
    fr([0x44ec836659c9528b, 0xed1f9b6e6ebb8439, 0x89cbf769915ebded, 0x12660ba2b4cee62a]),
    fr([0x1171326bf3ee92e3, 0xfe6f51c54d3978a6, 0x4b0fc9b01a3662e3, 0x0eb5f9c7ca642072]),
    fr([0xe0e20b5ae3288c40, 0x82995d5ef59bbf97, 0x9d1177db2431cb78, 0x0fbea79b7a5d8b5e]),
    fr([0x46861ddbd61ab5ac, 0xe008f7fe6c227119, 0x6ac8066663c68c9f, 0x05b719cf2bc23394]),
    fr([0xf2b6baa3a97802d2, 0x3f6c9ee43a7ab0a5, 0x081b80f58cac8776, 0x05fe8d565aede597]),
    fr([0x5de8b9c5bcac7298, 0x2b88532fd817811a, 0xd90e9c46b86a7fde, 0x2fca418f250f4226]),
    fr([0x06bce496e1c6c205, 0xb13c934bd5a27f7e, 0x3fd5106d1e8b198f, 0x06c52a2b4d052ab2]),
    fr([0xc870f590c87489b3, 0xa670fe69651a3276, 0x8f895a7a35f13237, 0x0760459b093daa96]),
];

#[rustfmt::skip]
#[cfg_attr(feature = "pq1fr", allow(dead_code))]
static PUBLIC_DATA_ZEROS: [Fr; 41] = [
    fr([0x0000000000000000, 0x0000000000000000, 0x0000000000000000, 0x0000000000000000]),
    fr([0xffadffd06bda94ec, 0x84623db01479b1b7, 0xbd94db29340650e5, 0x0783d20e10238ae5]),
    fr([0xf426dd2fd6d5cc8c, 0x6b0b58a94d7dd1ac, 0x4d948bbb4bebbf1d, 0x03dffce0c5a80966]),
    fr([0xa4e556e84eba04c0, 0xf3c3fefc0ea948b0, 0x7adcce42853ae724, 0x0c7004017056f613]),
    fr([0x176a4f9292f7cbe3, 0x789a5bc463fceb1c, 0x86e9a96fd498e736, 0x1d52af9cd9f69c12]),
    fr([0xf29df5315da44419, 0x73df9af4e4c57f6a, 0x5915a22173c73d80, 0x1ff1d5db01572c91]),
    fr([0xd30fd1285813ce07, 0xea8c3ed7580207cf, 0xbc71b42d80775c0c, 0x070dcbac794fa663]),
    fr([0x57499fff97220d66, 0xdf1fbf6b66fc4bc3, 0xb7243109ee0350d3, 0x02f09e5584d62da5]),
    fr([0x175f2d5727d268a4, 0xa4de67637563b7a8, 0xbfc502620fe15dd6, 0x16c8aff52f0422f4]),
    fr([0x99fcc82e2732f744, 0x9643c0768fde6572, 0xcd4b53459a08b495, 0x1c76b6744bc3d6b1]),
    fr([0x0ba614c4eb215581, 0x09ce8597d647ebfd, 0x7d8fe955f454cdb3, 0x12a6fac0fdfbd789]),
    fr([0x530f5f0f6f92b1e4, 0xcfed5190728ff712, 0x6b4b44c63fdeaf75, 0x002b13fd827e0e0d]),
    fr([0xb09db1a560349f4b, 0x0614ce68188b3421, 0x80534b815a326c2f, 0x1b61a4759569c7e3]),
    fr([0xbcd2c28b1d27f94e, 0x96a633ca5d12947f, 0x5d9d22f246795948, 0x24faee168ea3e7ce]),
    fr([0x49c2f80b43491c24, 0x4d3169290c5cd22c, 0x49601b0240d31942, 0x2c0e30deebb4fc99]),
    fr([0xe3d6ee7e1daa7a4b, 0xc9122f6f6ff53c5b, 0x43ee63f3ec7a5ff4, 0x1633b0cb253526da]),
    fr([0x0581bfa463983f43, 0x6142e9e0e29d66c2, 0xa93feb45f10ae47f, 0x21a12dfd04d263a6]),
    fr([0xc7a94033b02ef493, 0x1333c8243de05421, 0xcf983824fe510467, 0x0d02013ff44b6cc6]),
    fr([0x26878c8e69aa8a74, 0xc191325432ec3deb, 0x396d0cc32fe7e024, 0x2f99a81e7faafb4d]),
    fr([0x23915db3263507e3, 0x305201e70d552a4c, 0xead9c229631e4225, 0x0f608351d05582fb]),
    fr([0x8bc33c2da4db4ce6, 0x8a67b4454a5a8ff6, 0xb69950b47b17fb4b, 0x1a85d719ace8c684]),
    fr([0xcb744051e30f8653, 0xfd616d5bb9944e76, 0x84ae7fbc87886017, 0x0ca806e767c92a5a]),
    fr([0x74d74ead537241db, 0x29a0741ff744317f, 0x03883556c608e2ab, 0x2dcebbd4d2afb621]),
    fr([0x68a5c7d019b0c5a0, 0x34137ed87c901dd4, 0xd28927ed19b793b0, 0x0ceca69e0225bf70]),
    fr([0x81d6310e7cdbcdd4, 0xcef0df719453e3c7, 0x2f0ba1bec5cf90a4, 0x1983e65b490c4c4a]),
    fr([0x2aac71fe90fd69ce, 0xf14eede666b8ddf1, 0xf8034583bc6f2875, 0x076cd8d40f992539]),
    fr([0x437b2468ab598176, 0x686ec1274eb35882, 0x3b3def6da3c6dcf8, 0x0caa288adc7dc74c]),
    fr([0x0be46b43ecef6596, 0xf0b7ff3622802b91, 0xc55c50689d306b24, 0x0179c92d038dd475]),
    fr([0xfd9ccf95a7c9ca1c, 0x23acd0a0bf100ba8, 0x178e6de4e2fa4f46, 0x1e60a8b88790824b]),
    fr([0x81a74c39aa5aeb1c, 0x330936e59b5ac6aa, 0x2f857fb65f6e7db9, 0x0a0ce3ff3f93a8b6]),
    fr([0xa71f12ba02625df5, 0x9afc1f83a31ffbc7, 0xad6301fd100ffd64, 0x103f2e85701d4675]),
    fr([0xf554d8a02d3ecc90, 0x67d75841911691a9, 0x097c61cad83c2012, 0x1fb00a9227786ad2]),
    fr([0x763f750553a0fd9f, 0x72dd7184bf72b9a3, 0x6ede5f653e3aa908, 0x19aedacdf53ccbe4]),
    fr([0xeeb8502d52bb80e2, 0xe57ff0d73dcd2eee, 0x12decc723da5bc6e, 0x29c1557a25b705aa]),
    fr([0xb521fdf7811997b8, 0x71879d694b75e04e, 0xb94e39d5e675fc3e, 0x1bfa49b22303484f]),
    fr([0x6ab2b1672a1acf35, 0x94f9aecce72c6465, 0xf55608aa09cc2b4d, 0x15c54e05a78faa6d]),
    fr([0xb3d4947f66c9b194, 0xcd4d63c63d4c1af5, 0x1f0ad8d5932c215e, 0x1b5bf5d6a04a7fdc]),
    fr([0x295cbc70e991f729, 0x97669c98f410e18e, 0xa4f1de9e1a0d5d59, 0x0fdb0bd3ddf4531c]),
    fr([0xc8eddbca3b9052ab, 0x9055869f0a6707b5, 0xfe12ffdf5cbd7510, 0x1e8e5a078bc01f2b]),
    fr([0x48a19c390090c44c, 0xf77361434f18e77b, 0x568d97c6f8c70b9d, 0x2995c91c614c3274]),
    fr([0xafa15e57ab8202af, 0x8f841cd31d547f81, 0x520d43d238e19b2d, 0x070f5c59d4fda8ca]),
];

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec::Vec;
    use core::fmt::Write;

    use super::*;

    fn zeros(flavour: Flavour, height: usize) -> Vec<Fr> {
        let mut out = alloc::vec![Fr::ZERO];
        for _ in 0..height {
            let z = *out.last().unwrap();
            out.push(flavour.node(z, z));
        }
        out
    }

    fn source(name: &str, values: &[Fr]) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "static {name}: [Fr; {}] = [", values.len());
        for v in values {
            let [a, b, c, d] = v.to_canonical_limbs();
            let _ = writeln!(s, "    fr([{a:#018x}, {b:#018x}, {c:#018x}, {d:#018x}]),");
        }
        s.push_str("];\n");
        s
    }

    /// The empty trees' roots in the genesis block header (`block_header.nr`).
    #[test]
    fn the_empty_trees_have_the_protocols_roots() {
        let note_hash = Fr::from_canonical_limbs_const([
            0x8486_6355_9202_e4c6,
            0x8ef2_409a_3731_da8e,
            0x700b_4a43_d3f5_2bb8,
            0x2590_f2aa_b19d_d791,
        ]);
        let l1_to_l2 = Fr::from_canonical_limbs_const([
            0xf278_983c_64c1_1f7a,
            0x0af0_bff3_ea0d_43e8,
            0xb56d_6b3f_607c_bc9c,
            0x0fef_6d80_d311_09dd,
        ]);
        assert_eq!(MERKLE.zeros.get(42), Some(&note_hash));
        assert_eq!(MERKLE.zeros.get(36), Some(&l1_to_l2));
    }

    #[test]
    fn the_empty_subtree_hashes_are_the_computed_ones() {
        let cases = [
            ("MERKLE_ZEROS", MERKLE, 42),
            ("NOTE_HASH_ZEROS", NOTE_HASH, 42),
            ("L1_TO_L2_ZEROS", L1_TO_L2, 36),
            ("NULLIFIER_ZEROS", NULLIFIER, 42),
            ("PUBLIC_DATA_ZEROS", PUBLIC_DATA, 40),
            #[cfg(feature = "pq1fr")]
            ("VALIDATED_CLASS_ZEROS", VALIDATED_CLASS, 20),
        ];
        let mut expected = String::new();
        let mut equal = true;
        for (name, flavour, height) in cases {
            let computed = zeros(flavour, height);
            expected.push_str(&source(name, &computed));
            // A flavour may hold more levels than its tree (the L1-to-L2 tree shares the note hash
            // tree's without `pq1fr`).
            equal &= flavour.zeros.get(..=height) == Some(computed.as_slice());
        }
        assert!(equal, "the constants differ from the computed hashes:\n{expected}");
    }
}
