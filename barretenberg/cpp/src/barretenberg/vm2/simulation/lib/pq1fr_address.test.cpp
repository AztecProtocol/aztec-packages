// pq1-fr public keys, address derivation and the ivpkMHash wire format in the AVM (leanvm-bake
// aztec_state/pq1fr/SPEC.md §4, §8.6). Only built into the tests' assertions under AZTEC_PQ1FR.
#include <gmock/gmock.h>
#include <gtest/gtest.h>

#include <map>
#include <string>

#include "barretenberg/serialize/msgpack_impl.hpp"
#include "barretenberg/vm2/common/avm_io.hpp"
#include "barretenberg/vm2/common/aztec_types.hpp"
#include "barretenberg/vm2/simulation/events/address_derivation_event.hpp"
#include "barretenberg/vm2/simulation/events/event_emitter.hpp"
#include "barretenberg/vm2/simulation/gadgets/address_derivation.hpp"
#include "barretenberg/vm2/simulation/lib/contract_crypto.hpp"
#include "barretenberg/vm2/simulation/standalone/pure_poseidon2.hpp"
#include "barretenberg/vm2/simulation/testing/mock_ecc.hpp"
#include "barretenberg/vm2/testing/fixtures.hpp"

#ifdef AZTEC_PQ1FR

namespace bb::avm2::simulation {
namespace {

using ::testing::IsEmpty;
using ::testing::SizeIs;
using ::testing::StrictMock;

// vectors.json "contract" (pq1fr.py): sk 0x5ec2e7 with the stand-in ML-KEM key, salt 0x5a17, init 0x1717, deployer
// 0xde9.
ContractInstance vector_instance()
{
    return ContractInstance{
        .salt = FF(0x5a17),
        .deployer = AztecAddress(0xde9),
        .current_contract_class_id = FF("0x0d437dd92fd89d7933fb10ca29b7690f660036d8a80b02d5e5399cca9a33aa5c"),
        .original_contract_class_id = FF("0x0d437dd92fd89d7933fb10ca29b7690f660036d8a80b02d5e5399cca9a33aa5c"),
        .initialization_hash = FF(0x1717),
        .immutables_hash = FF(0),
        .public_keys =
            PublicKeys{
                .nullifier_key_hash = FF("0x00da93183e7de8b188ff0f9a078fe53e952a5ef87f47e7d0ce65cae38cbe210e"),
                .incoming_viewing_key_hash = FF("0x16ed3869781d9cd96950919d134331c91dc506229a3edbc4a4395bfdee8de4aa"),
                .outgoing_viewing_key_hash = FF("0x1c99102debd2bd77d465061e8fecd7055e9244c3fb32e12fc013000475f8c637"),
                .tagging_key_hash = FF("0x0cfe210c6e99044b41e69f5c9895fe55591cf865e9a3b68fbbcd47a40cf4acec"),
                .message_signing_key_hash = FF("0x15c9f14d60bf819399f170150d4f9a74735fb9049d0e6fa4f95506f949ddca79"),
                .fallback_key_hash = FF(0),
            },
    };
}

const FF VECTOR_ADDRESS("0x1bdcb43a45a924f3a83e3b19ef12fce42ad229b32521d16d3970b9460bb4ca9c");

TEST(AvmPq1FrAddressTest, PublicKeysAreSixHashes)
{
    const auto instance = vector_instance();
    EXPECT_THAT(instance.public_keys.to_fields(), SizeIs(6));
    EXPECT_EQ(hash_public_keys(instance.public_keys),
              FF("0x0612d4bf3f2f4ae046cc3a18439f85a368c6a4641ce1f2dabfb79b2224e38d2c"));
}

TEST(AvmPq1FrAddressTest, ContractAddressMatchesTheVector)
{
    EXPECT_EQ(compute_contract_address(vector_instance()), VECTOR_ADDRESS);
}

// vectors.json "genesis_canonical": ContractClassRegistry's derived address (salt 1, deployer = magic address 1,
// init and immutables 0, six zero key hashes, SPEC §8.1-8.2).
TEST(AvmPq1FrAddressTest, ProtocolContractDerivedAddress)
{
    const FF class_id("0x1675353a34953da0f92e6a6babf01bd142a9966451893d094753b9d9ecaac59d");
    const ContractInstance instance{ .salt = FF(1),
                                     .deployer = AztecAddress(1),
                                     .current_contract_class_id = class_id,
                                     .original_contract_class_id = class_id };
    EXPECT_EQ(compute_contract_address(instance),
              FF("0x08b2953984a8b4660f2f2b188f92f4883e8b88a153cae8a460caad2a8d9d588f"));
}

TEST(AvmPq1FrAddressTest, GadgetDerivesWithoutEccOrPoseidon2Events)
{
    EventEmitter<AddressDerivationEvent> emitter;
    PurePoseidon2 poseidon2;
    StrictMock<MockEcc> ecc; // any ECC call fails the test
    AddressDerivation address_derivation(poseidon2, ecc, emitter);

    const auto instance = vector_instance();
    address_derivation.assert_derivation(VECTOR_ADDRESS, instance);
    auto events = emitter.dump_events();
    ASSERT_THAT(events, SizeIs(1));
    EXPECT_EQ(events[0].address, VECTOR_ADDRESS);
    EXPECT_EQ(events[0].preaddress, VECTOR_ADDRESS);
    EXPECT_EQ(events[0].public_keys_hash, hash_public_keys(instance.public_keys));
    EXPECT_EQ(events[0].incoming_viewing_key_hash, instance.public_keys.incoming_viewing_key_hash);
    EXPECT_EQ(events[0].partial_address,
              compute_partial_address(instance, compute_salted_initialization_hash(instance)));

    // cache hit: no new event
    address_derivation.assert_derivation(VECTOR_ADDRESS, instance);
    EXPECT_THAT(emitter.dump_events(), IsEmpty());

    // a wrong address is rejected
    EXPECT_THROW(address_derivation.assert_derivation(VECTOR_ADDRESS + FF(1), instance), std::exception);
}

template <typename T> std::map<std::string, msgpack::object> msgpack_map(T value, msgpack::object_handle& handle)
{
    msgpack::sbuffer buffer;
    msgpack::pack(buffer, value);
    handle = msgpack::unpack(buffer.data(), buffer.size());
    std::map<std::string, msgpack::object> map;
    handle.get().convert(map);
    return map;
}

template <typename T> T msgpack_roundtrip(T value)
{
    msgpack::sbuffer buffer;
    msgpack::pack(buffer, value);
    T out{};
    msgpack::unpack(buffer.data(), buffer.size()).get().convert(out);
    return out;
}

TEST(AvmPq1FrAddressTest, WireFormatUsesIvpkMHash)
{
    const auto keys = vector_instance().public_keys;
    msgpack::object_handle handle;
    const auto keys_map = msgpack_map(keys, handle);
    EXPECT_THAT(keys_map, SizeIs(6));
    EXPECT_TRUE(keys_map.contains("ivpkMHash"));
    EXPECT_FALSE(keys_map.contains("ivpkM"));
    EXPECT_EQ(msgpack_roundtrip(keys), keys);

    const PublicKeysHint hint{ .npk_m_hash = keys.nullifier_key_hash,
                               .ivpk_m_hash = keys.incoming_viewing_key_hash,
                               .ovpk_m_hash = keys.outgoing_viewing_key_hash,
                               .tpk_m_hash = keys.tagging_key_hash,
                               .mspk_m_hash = keys.message_signing_key_hash,
                               .fbpk_m_hash = keys.fallback_key_hash };
    msgpack::object_handle hint_handle;
    const auto hint_map = msgpack_map(hint, hint_handle);
    EXPECT_THAT(hint_map, SizeIs(6));
    EXPECT_TRUE(hint_map.contains("ivpkMHash"));
    EXPECT_FALSE(hint_map.contains("ivpkM"));
    EXPECT_EQ(msgpack_roundtrip(hint), hint);

    // The hint (TS -> C++) and the instance (cdb) shapes carry the same keys.
    for (const auto& [key, _] : hint_map) {
        EXPECT_TRUE(keys_map.contains(key)) << key;
    }
}

} // namespace
} // namespace bb::avm2::simulation

#endif // AZTEC_PQ1FR
