// pq1-fr against the reference vectors (leanvm-bake aztec_state/pq1fr/vectors.json, from pq1fr.py rev 1).
// Independent of AZTEC_PQ1FR: these check the hash itself, the C ABI, and tree roots built from it.
#include "barretenberg/crypto/pq1fr/pq1fr.hpp"

#include <gtest/gtest.h>

#include <map>
#include <string>
#include <vector>

extern "C" {
void bb_pq1fr_domain_key(const char* domain, size_t len, uint8_t* key_out);
void bb_pq1fr_hash(const uint8_t* key, const uint8_t* elems, size_t n, uint8_t* out);
}

using namespace bb;
using namespace bb::crypto;

namespace {

// Copied from vectors.json (pq1fr.py rev 1). Integers big-endian hex.
const std::vector<std::pair<std::string, std::string>> DOMAIN_KEYS = {
    { "NOTE_HASH_NODE", "c6a451a0762d13e2f00fd4c1b8e30a8f1e9a91da75e4c183beababfb3ad63508" },
    { "NULLIFIER_NODE", "235536ac457264b2aef29ff12758b097ea6303e96ac033961cde9b690b38f537" },
    { "PUBLIC_DATA_NODE", "0669d3ab35161cd7d36235dcac47821261495d4ad114fc29c9815dc6c070f504" },
    { "L1_TO_L2_NODE", "a06fa3d6e3efa1ea886ca315fb31908c0448d70b6d2a34595adee822ed69d6b7" },
    { "NULLIFIER_LEAF", "b1eca440bcffb421ecbc570f1e9dc3797bc1a801ae723f583c43c3552c86ae0f" },
    { "PUBLIC_DATA_LEAF", "1e3a128d4ed1a8cf1b4d248395971d8b436a4357b510151bc98347fffbfde2ac" },
};
struct HashSample {
    std::string domain;
    std::vector<std::string> inputs;
    std::string out;
    std::string raw;
};
const std::vector<HashSample> HASH_SAMPLES = {
    { "NOTE_HASH_NODE",
      { "0x00000000000000000000000000000000000000000000000000000000012345c9",
        "0x0000000000000000000000000000000000000000000000000000000002468b30" },
      "0x1ce8de670fcbed8568f4ba1bef2baf4a9680aebbd26245d23bf59097fc30d262",
      "62d230fc9790f53bd24562d2bbae80964aaf2bef1bbaf46885edcb0f67dee87c" },
    { "NULLIFIER_NODE",
      { "0x00000000000000000000000000000000000000000000000000000000012345c9",
        "0x0000000000000000000000000000000000000000000000000000000002468b30" },
      "0x0ac4e3bba0651e06d6aa270073bce188bd84ca73cd46bf1596e976d3bffc5778",
      "7857fcbfd376e99615bf46cd73ca84bd88e1bc730027aad6061e65a0bbe3c40a" },
    { "PUBLIC_DATA_NODE",
      { "0x00000000000000000000000000000000000000000000000000000000012345d7",
        "0x0000000000000000000000000000000000000000000000000000000002468b3e" },
      "0x02f1e7e474d18ac8060f4a8a7347f356a7415acddebf677895ea6ec1a8937146",
      "467193a8c16eea957867bfdecd5a41a756f347738a4a0f06c88ad174e4e7f182" },
    { "L1_TO_L2_NODE",
      { "0x00000000000000000000000000000000000000000000000000000000012345c2",
        "0x0000000000000000000000000000000000000000000000000000000002468b29" },
      "0x1805cd1122335ae815a523cd0314cc3ded43cac44eaf5f805edaf4eb0841679b",
      "9b674108ebf4da5e805faf4ec4ca43ed3dcc1403cd23a515e85a332211cd0598" },
    { "NULLIFIER_LEAF",
      { "0x00000000000000000000000000000000000000000000000000000000012345c9",
        "0x0000000000000000000000000000000000000000000000000000000002468b30",
        "0x000000000000000000000000000000000000000000000000000000000369d097" },
      "0x073b3a79645d841398d1b532c47ddff1d32440548d25961fd16e67ee6eb6ef35",
      "35efb66eee676ed11f96258d544024d3f1df7dc432b5d19813845d64793a3be7" },
    { "PUBLIC_DATA_LEAF",
      { "0x00000000000000000000000000000000000000000000000000000000012345d7",
        "0x0000000000000000000000000000000000000000000000000000000002468b3e",
        "0x000000000000000000000000000000000000000000000000000000000369d0a5",
        "0x00000000000000000000000000000000000000000000000000000000048d160c" },
      "0x09cb7c7801de5113431038c29ffc737de501db3765a3405cc03b4bc549515929",
      "29595149c54b3bc05c40a36537db01e57d73fc9fc23810431351de01787ccbc9" },
    { "NULLIFIER_LEAF",
      { "0x0000000000000000000000000000000000000000000000000000000000000001",
        "0x0000000000000000000000000000000000000000000000000000000000000002",
        "0x30644e72e131a029b85045b68181585d2833e84879b9709143e1f593f0000000" },
      "0x110947aa1f105537167e3e4362508775d6033955a9f68e3583c338282511f7cb",
      "" },
};
struct TreeVectors {
    std::string node_domain;
    size_t height;
    std::string z1, z2, empty_root, root_1_2_3;
};
const std::vector<TreeVectors> TREES = {
    { "NOTE_HASH_NODE",
      42,
      "0x036cb02bae533c649c6d8c41b7cd0060a31573fd9f65793c95c9c792d09c7e3c",
      "0x0547508476b2dcdeeceafb451590e581747f443339ea71befb824f24954062e9",
      "0x1df2efeae2589f92ad8550e14561761d0fb2cf18e0a52bdc84285c10b0b7a79e",
      "0x0cc2502e50025d84b01576101248b97d8f9d65fd3618e537ed968c370ae21d07" },
    { "NULLIFIER_NODE",
      42,
      "0x180434a155f7b61321edc7681e1a53825f81f2171978297574349140f488f04d",
      "0x0eaee8884eb60383afc9b2bdb5abf25e018a512bbaf075cbbfecd6dc01d19786",
      "0x1c5c452bd77f3c45e91c11e8a9b47e7fa952179b8a61d0b94926c32ed63565cb",
      "0x197e49d1b8d879aa1ec7a3b9ddc33fae2d2df1d0d854bcc7187cbc5a3097e532" },
    { "PUBLIC_DATA_NODE",
      40,
      "0x0a8c3bf1174dfb0af68d5af2b7b54c44f54c56e27b5d5d747f0ce8fff65d9957",
      "0x1cfad65e0efc7966805d37c560bb967ec73d72c7daea834dc142fe71e4c43c9f",
      "0x1cff3694fea149ced719d992afe2c13eca7f608b40c2f795798297f496704be4",
      "0x1eb5e7aa2d6dd749edf326102599ca616cb04e301490c66f88b312c149b8fce2" },
    { "L1_TO_L2_NODE",
      36,
      "0x04234e29eda497bdfba75e7458071e7fb1d0bf66189e0e67bd696cfa20cabced",
      "0x0fa46ac0a17b7f02fe545e567addad0bff412a4cd626dbbc96556979df9b0774",
      "0x173de2b8c4b0b6adecd80934dc1df71745bf9b359f382502ae6a149ea536c391",
      "0x11cabd37365c4f93fd89c54bb0c0de365038fc5a4bfa585b1180f6dff8432d18" },
};
const std::string NULLIFIER_GENESIS_ROOT = "0x089994af3af4b9ecfa9e9ebc95f52f4151792d8ca82449e1dd3c0cf8affd201b";
const std::string NULLIFIER_GENESIS_LEAF_LAST = "0x0cbc081b0d9353e0202e66e6dfed9c3c49bce8f844c5d8405d005168dc631b1f";
const std::string PUBLIC_DATA_GENESIS_ROOT = "0x1d70dff85621d0f70d5fdb6d506da2b973341a92a4c024191854d40661a78ebe";
const std::string PUBLIC_DATA_GENESIS_LEAF_LAST = "0x19493ce0b2eb167c8ecfc0c92b07a2a2cd50ea5a3411a1049a3220e1e70b087c";
const uint64_t PATH_INDEX = 2;
const std::string PATH_LEAF = "0x0000000000000000000000000000000000000000000000000000000000000007";
const std::vector<std::string> PATH_SIBLINGS = {
    "0x0000000000000000000000000000000000000000000000000000000000000008",
    "0x0c617fc64d6688902aec85704cf2473acdddd58875ff9f7cefcc4d8ea00b8132",
    "0x08e2df4aa78b1a70edf07d18859f82235ca2da80c4bb85438b095c39da884529",
    "0x178989763895a3b996fa6567cf1bec60962bb9d2cd1b67c07826b055b48de4f5",
    "0x0594c84285c30a6c50e7301cb10f06c174d6524cf526e9375cbb3bba38404ba3",
    "0x072522edb66b1ba5f0be82eed8895abe5dbab064f24271592b8eb8e2ea63d382",
    "0x0f9ca6d1d7b279d0c69728a9d8bde3dd229a7875010d93ebf5632a87339fca5f",
    "0x11e678ef9125fc4136780f49e45bbfa18ec01300bdef686e63ba659c68e66a32",
    "0x02ffb30dc1d4e9a8b533fa19949cd89d2fdcc9b2e5b8d7643de9dfbe1e075e4f",
    "0x0f6c2b20cbf1615777cfde43a10a32717fe69783681bec2e6d0b2d3406dbae03",
    "0x1daf04424665545dddf2a486b78875e99525b054627d2b63e39ddaeb31dc3517",
    "0x15e90aa61d9bfe96e885ddd8e637664d6948e5f5dc62195aad80cb8a34a0a78b",
    "0x1b90c46c65938947e2dd81a488773c2bc3445f2f783cfdc14741fd94487c6367",
    "0x0923c45cea984ffe8abb8234900d3a87b7d99e39e9415aa8027fab6c8cc8a629",
    "0x13bb721357a6eb9221863842279fad726583361abfaf1ada86adc73bba09be24",
    "0x0c12e2c69598270663454923b05b5b9cb6193450871ba5574ee1f824d822c67f",
    "0x12c736e9182c880c284c2787ce22c8c36d34ffb512fd4d560aa481fd300ade8c",
    "0x035daa2e69db9817dd5ce2d20cba12b56c20fc9b95cc63b4fa265808d6b6f644",
    "0x1cbd47e66f1846352768847fcda03d39e714f97859b70f4e9799df118408e4c2",
    "0x1c6f8e29278722cea8f4d0c60e3d5b3e377c309eeb11bf9bc1361e5a1651e403",
    "0x14bfcbe7cb989810be92482f15f9848503f0a3b720c52f2fed575a6068a0c9a3",
    "0x101d4812c53dd9597e178f46446e63602b0da508332162eda4ed288a3ec808a7",
    "0x12331d3ecba7efede99d12819f35f32f78d77efa1d0537c015a02221642a74e0",
    "0x03fa1dcdca814956e9ce4c8aa16567e54225d6ad047b851e3d34fafe786028f5",
    "0x0e398b041e2c9db0fde4ca2957eace8392af43cebb8bfb8a8bffd61f62621b83",
    "0x1224db3c28c05eea3617272bbee0e9af9d98ea9e989bc9533b88b6e33b03e6b7",
    "0x050b2544313a5efa7101e03ff9f35dedc0b39b82c63fbc1a0ee6aa2dce7a381c",
    "0x0bc57adb46eb718d833e22f77ef905471d9fdec99b26dda82b4fc1011c1a0a82",
    "0x106d9622307dbe74cc12dfb1063f682beb9207b4b12c3c9ad353141d4fbddb3e",
    "0x0bc9c89eec204c14eb4c076cdb4ac10732c26e3e61aa2d17c17e930d7441fef9",
    "0x19bd414414c940d8a094abd06cd00f8f932c0a73e8a31b00958a7e89f388dccd",
    "0x0701fe6addb15c38e2f7087d5132d849403b0b90edfb3062b1cdb715ecb8bf3a",
    "0x1b3f7c38300fa8de2cac520955e45af8dca21e6355f3d0b53cc48b4065d98260",
    "0x084bd46d50f535f4d12ef7305c63550733dcd0fd0d208a088919a6dc64979c83",
    "0x0fd93f747c70f3e608b00ccc14cc102ef84690823e4577e286c206f2025451c5",
    "0x11d6a9a4951c77ce6aec7bcee2752d682e055e8f1f6ead81b7c9d0750bc3146a",
    "0x1ee64f0bf5c10e4115d591536109e52ff8220135395a45302ff141ac49aace91",
    "0x00de81fefe4e4311c588052fa3289dceedbcc5bd8fc12fd00428233c87ea1bc8",
    "0x132b4e3efd0e8fadb541e4e49effcbbd133c8fd3014af3a1fa94ef3af1572e71",
    "0x027460f99a6cdadc3ae46b8a5cea2da16b4efa1d2271c8899eb3c4b5dd2e7135",
    "0x03f0b6953184c67fd2e569e5487a728086a730fbb148f2d4aebddfbdd89ce7b6",
    "0x0a76aed4395b19b493d02974324089329997db4c7586e29addd7fe026a66ed97",
};
const std::string PATH_ROOT = "0x1e3618445fd62fe48ed4097fd3f77c247bb5e203a61034f3bf2293239c31ec61";
const std::vector<std::string> PATH_LEAVES = { "0x0000000000000000000000000000000000000000000000000000000000000005",
                                               "0x0000000000000000000000000000000000000000000000000000000000000006",
                                               "0x0000000000000000000000000000000000000000000000000000000000000007",
                                               "0x0000000000000000000000000000000000000000000000000000000000000008",
                                               "0x0000000000000000000000000000000000000000000000000000000000000009" };
const std::string INF = "0x30644e72e131a029b85045b68181585d2833e84879b9709143e1f593f0000000";

std::string hex(const pq1fr::Bytes32& b)
{
    static constexpr char digits[] = "0123456789abcdef";
    std::string s;
    for (auto byte : b) {
        s += digits[byte >> 4];
        s += digits[byte & 0xf];
    }
    return s;
}

const pq1fr::Key& key_of(const std::string& domain)
{
    static std::map<std::string, pq1fr::Key> keys;
    auto it = keys.find(domain);
    if (it == keys.end()) {
        it = keys.emplace(domain, pq1fr::domain_key(domain)).first;
    }
    return it->second;
}

fr H(const std::string& domain, const std::vector<fr>& in)
{
    return pq1fr::hash(key_of(domain), in);
}

std::vector<fr> zeros(const std::string& node_domain, size_t height)
{
    std::vector<fr> z{ fr::zero() };
    for (size_t i = 0; i < height; ++i) {
        z.push_back(H(node_domain, { z.back(), z.back() }));
    }
    return z;
}

fr full_root(const std::string& node_domain, size_t height, std::vector<fr> layer)
{
    auto z = zeros(node_domain, height);
    for (size_t level = 0; level < height; ++level) {
        if (layer.size() % 2 == 1) {
            layer.push_back(z[level]);
        }
        std::vector<fr> next;
        for (size_t i = 0; i < layer.size(); i += 2) {
            next.push_back(H(node_domain, { layer[i], layer[i + 1] }));
        }
        layer = next.empty() ? std::vector<fr>{ z[level + 1] } : next;
    }
    return layer[0];
}

} // namespace

TEST(Pq1Fr, DomainKeys)
{
    for (const auto& [domain, key] : DOMAIN_KEYS) {
        EXPECT_EQ(hex(pq1fr::domain_key(domain)), key) << domain;
        pq1fr::Key via_c;
        bb_pq1fr_domain_key(domain.data(), domain.size(), via_c.data());
        EXPECT_EQ(hex(via_c), key) << domain;
    }
    EXPECT_EQ(hex(pq1fr::NoteHashNode::key()), DOMAIN_KEYS[0].second);
    EXPECT_EQ(hex(pq1fr::NullifierNode::key()), DOMAIN_KEYS[1].second);
    EXPECT_EQ(hex(pq1fr::PublicDataNode::key()), DOMAIN_KEYS[2].second);
    EXPECT_EQ(hex(pq1fr::L1ToL2Node::key()), DOMAIN_KEYS[3].second);
    EXPECT_EQ(hex(pq1fr::NullifierLeaf::key()), DOMAIN_KEYS[4].second);
    EXPECT_EQ(hex(pq1fr::PublicDataLeaf::key()), DOMAIN_KEYS[5].second);
}

TEST(Pq1Fr, HashSamples)
{
    for (const auto& sample : HASH_SAMPLES) {
        std::vector<fr> in;
        std::vector<uint8_t> le;
        std::vector<uint8_t> be;
        for (const auto& x : sample.inputs) {
            in.emplace_back(x);
            uint8_t buf[32];
            pq1fr::write_le32(in.back(), buf);
            le.insert(le.end(), buf, buf + 32);
            std::vector<uint8_t> b(32);
            fr::serialize_to_buffer(in.back(), b.data());
            be.insert(be.end(), b.begin(), b.end());
        }
        if (!sample.raw.empty()) {
            EXPECT_EQ(hex(pq1fr::raw_keyed(key_of(sample.domain), le)), sample.raw) << sample.domain;
        }
        EXPECT_EQ(H(sample.domain, in), fr(sample.out)) << sample.domain;
        // The C ABI, on big-endian canonical bytes as wsdb passes them.
        uint8_t out[32];
        bb_pq1fr_hash(key_of(sample.domain).data(), be.data(), in.size(), out);
        EXPECT_EQ(fr::serialize_from_buffer(out), fr(sample.out)) << sample.domain;
    }
    // The tail sentinel is r - 1.
    EXPECT_EQ(pq1fr::indexed_tail_sentinel(), fr(INF));
}

TEST(Pq1Fr, TreeZerosAndRoots)
{
    for (const auto& t : TREES) {
        auto z = zeros(t.node_domain, t.height);
        EXPECT_EQ(z[1], fr(t.z1)) << t.node_domain;
        EXPECT_EQ(z[2], fr(t.z2)) << t.node_domain;
        EXPECT_EQ(z[t.height], fr(t.empty_root)) << t.node_domain;
        EXPECT_EQ(full_root(t.node_domain, t.height, { fr(1), fr(2), fr(3) }), fr(t.root_1_2_3)) << t.node_domain;
    }
}

TEST(Pq1Fr, IndexedGenesisRoots)
{
    // 128 padding leaves: key i, next i + 1 at index i + 1; the last has next r - 1 at index 0.
    const size_t n = 128;
    std::vector<fr> nullifiers;
    std::vector<fr> public_data;
    for (size_t i = 0; i < n; ++i) {
        fr next = i + 1 < n ? fr(i + 1) : pq1fr::indexed_tail_sentinel();
        fr next_index = i + 1 < n ? fr(i + 1) : fr(0);
        nullifiers.push_back(H("NULLIFIER_LEAF", { fr(i), next, next_index }));
        public_data.push_back(H("PUBLIC_DATA_LEAF", { fr(i), fr(0), next, next_index }));
    }
    EXPECT_EQ(nullifiers.back(), fr(NULLIFIER_GENESIS_LEAF_LAST));
    EXPECT_EQ(public_data.back(), fr(PUBLIC_DATA_GENESIS_LEAF_LAST));
    EXPECT_EQ(full_root("NULLIFIER_NODE", 42, nullifiers), fr(NULLIFIER_GENESIS_ROOT));
    EXPECT_EQ(full_root("PUBLIC_DATA_NODE", 40, public_data), fr(PUBLIC_DATA_GENESIS_ROOT));
}

TEST(Pq1Fr, NoteHashPath)
{
    fr cur(PATH_LEAF);
    uint64_t index = PATH_INDEX;
    for (const auto& s : PATH_SIBLINGS) {
        cur = (index & 1) == 0 ? H("NOTE_HASH_NODE", { cur, fr(s) }) : H("NOTE_HASH_NODE", { fr(s), cur });
        index >>= 1;
    }
    EXPECT_EQ(cur, fr(PATH_ROOT));
    std::vector<fr> leaves;
    for (const auto& l : PATH_LEAVES) {
        leaves.emplace_back(l);
    }
    EXPECT_EQ(full_root("NOTE_HASH_NODE", 42, leaves), fr(PATH_ROOT));
}

// The address domains (SPEC §3-4) against vectors.json "contract" and "genesis_canonical" (rev 3).
TEST(Pq1Fr, ContractAddressDomains)
{
    EXPECT_EQ(hex(pq1fr::SaltedInitializationHash::key()),
              "19d4c19ac135ffdf62bbda56e25c0b22fc49be7b73410125697a5d22bb22062f");
    EXPECT_EQ(hex(pq1fr::PartialAddress::key()), "e1dbb6e25f435d8ae86971048af41d851aa0cddedf63c8d40893fee28aef6370");
    EXPECT_EQ(hex(pq1fr::PublicKeysHash::key()), "43d6b8d3bf0c9b77bed8dd616136bcb3fe02db2e87bede88461a5deadeab6c68");
    EXPECT_EQ(hex(pq1fr::ContractAddress::key()), "f8c928f30d582844e690e4d697b78b68a2c8a2eeb467bff69b3a2227c59233e9");

    // vectors.json "contract": six key hashes (sk 0x5ec2e7, stand-in ek), salt 0x5a17, init 0x1717, deployer 0xde9.
    const std::vector<fr> keys = { fr("0x00da93183e7de8b188ff0f9a078fe53e952a5ef87f47e7d0ce65cae38cbe210e"),
                                   fr("0x16ed3869781d9cd96950919d134331c91dc506229a3edbc4a4395bfdee8de4aa"),
                                   fr("0x1c99102debd2bd77d465061e8fecd7055e9244c3fb32e12fc013000475f8c637"),
                                   fr("0x0cfe210c6e99044b41e69f5c9895fe55591cf865e9a3b68fbbcd47a40cf4acec"),
                                   fr("0x15c9f14d60bf819399f170150d4f9a74735fb9049d0e6fa4f95506f949ddca79"),
                                   fr::zero() };
    const fr keys_hash = pq1fr::hash<pq1fr::PublicKeysHash>(keys);
    EXPECT_EQ(keys_hash, fr("0x0612d4bf3f2f4ae046cc3a18439f85a368c6a4641ce1f2dabfb79b2224e38d2c"));
    const std::vector<fr> salted_in = { fr(0x5a17), fr(0x1717), fr(0xde9), fr::zero() };
    const fr salted = pq1fr::hash<pq1fr::SaltedInitializationHash>(salted_in);
    const std::vector<fr> partial_in = { fr("0x0d437dd92fd89d7933fb10ca29b7690f660036d8a80b02d5e5399cca9a33aa5c"),
                                         salted };
    const fr partial = pq1fr::hash<pq1fr::PartialAddress>(partial_in);
    const std::vector<fr> address_in = { keys_hash, partial };
    EXPECT_EQ(pq1fr::hash<pq1fr::ContractAddress>(address_in),
              fr("0x1bdcb43a45a924f3a83e3b19ef12fce42ad229b32521d16d3970b9460bb4ca9c"));
}
