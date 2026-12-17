#include "aes128.hpp"
#include "barretenberg/circuit_checker/circuit_checker.hpp"
#include "barretenberg/crypto/aes128/aes128.hpp"
#include "barretenberg/stdlib_circuit_builders/ultra_circuit_builder.hpp"
#include <cassert>
#include <cstdint>
#include <vector>

using namespace bb;
using namespace bb::stdlib;

// Helper function to create field element as either constant or witness
field_t<UltraCircuitBuilder> create_field_element(UltraCircuitBuilder& builder, const uint256_t& value, bool as_witness)
{
    if (as_witness) {
        return field_t<UltraCircuitBuilder>(witness_t(&builder, fr(value)));
    } else {
        return field_t<UltraCircuitBuilder>(value);
    }
}

namespace {
uint256_t convert_bytes(const uint8_t* data)
{
    uint256_t converted(0);
    for (uint64_t i = 0; i < 16; ++i) {
        converted += uint256_t(static_cast<uint64_t>(data[i])) << uint256_t((15 - i) * 8);
    }
    return converted;
}

template <size_t KEY_BITS>
std::vector<field_t<UltraCircuitBuilder>> run_circuit(UltraCircuitBuilder& builder,
                                                      const std::vector<field_t<UltraCircuitBuilder>>& input,
                                                      const field_t<UltraCircuitBuilder>& iv,
                                                      const std::vector<uint8_t>& key,
                                                      uint8_t config)
{
    stdlib::aes128::aes_key<UltraCircuitBuilder, KEY_BITS> key_fields;
    for (size_t i = 0; i < key_fields.size(); ++i) {
        // Key block 0 is a witness when bit 0 is set, key block 1 when bit 3 is set.
        const bool as_witness = (config & (i == 0 ? 0x01 : 0x08)) != 0;
        key_fields[i] = create_field_element(builder, convert_bytes(key.data() + i * 16), as_witness);
    }
    return stdlib::aes128::encrypt_buffer_cbc<KEY_BITS>(input, iv, key_fields);
}
} // namespace

/**
 * Input layout:
 *   byte 0:       config. bit 0: key block 0 is a witness; bit 1: IV is a witness; bit 2: AES-256 (else AES-128);
 *                 bit 3: key block 1 is a witness (AES-256 only)
 *   bytes 1-32:   key (AES-128 uses bytes 1-16)
 *   bytes 33-48:  IV
 *   then:         one config byte per block (bit 0: block is a witness), followed by the plaintext blocks
 */
extern "C" int LLVMFuzzerTestOneInput(const uint8_t* Data, size_t Size)
{
    constexpr size_t KEY_OFFSET = 1;
    constexpr size_t IV_OFFSET = KEY_OFFSET + 32;
    constexpr size_t DATA_OFFSET = IV_OFFSET + 16;
    if (Size < DATA_OFFSET) {
        return 0;
    }

    UltraCircuitBuilder builder;

    const uint8_t config = Data[0];
    const bool iv_as_witness = (config & 0x02) != 0;
    const bool use_aes256 = (config & 0x04) != 0;

    const std::vector<uint8_t> key_vec(Data + KEY_OFFSET, Data + KEY_OFFSET + (use_aes256 ? 32 : 16));
    const std::vector<uint8_t> iv_vec(Data + IV_OFFSET, Data + IV_OFFSET + 16);

    size_t num_blocks = (Size > DATA_OFFSET) ? (Size - DATA_OFFSET) / 17 : 1;
    if (num_blocks == 0) {
        num_blocks = 1;
    }
    std::vector<uint8_t> block_config;
    for (size_t i = 0; i < num_blocks; ++i) {
        block_config.push_back(DATA_OFFSET + i < Size ? Data[DATA_OFFSET + i] : 0);
    }
    std::vector<uint8_t> input_vec;
    const size_t input_start = DATA_OFFSET + num_blocks;
    for (size_t i = 0; i < num_blocks * 16; ++i) {
        input_vec.push_back(input_start + i < Size ? Data[input_start + i] : 0);
    }

    std::vector<field_t<UltraCircuitBuilder>> input_field;
    for (size_t i = 0; i < num_blocks; ++i) {
        const bool as_witness = (block_config[i] & 0x01) != 0;
        input_field.push_back(create_field_element(builder, convert_bytes(input_vec.data() + i * 16), as_witness));
    }
    const field_t<UltraCircuitBuilder> iv_field =
        create_field_element(builder, convert_bytes(iv_vec.data()), iv_as_witness);

    const auto circuit_output = use_aes256 ? run_circuit<256>(builder, input_field, iv_field, key_vec, config)
                                           : run_circuit<128>(builder, input_field, iv_field, key_vec, config);

    std::vector<uint8_t> circuit_bytes;
    for (const auto& field_elem : circuit_output) {
        const uint256_t value = field_elem.get_value();
        for (uint64_t i = 15; i != static_cast<uint64_t>(-1); --i) {
            circuit_bytes.push_back(static_cast<uint8_t>((value >> (i * 8)) & 0xFF));
        }
    }

    std::vector<uint8_t> ref_output = input_vec;
    std::vector<uint8_t> ref_iv = iv_vec;
    if (use_aes256) {
        crypto::aes256_encrypt_buffer_cbc(ref_output.data(), ref_iv.data(), key_vec.data(), ref_output.size());
    } else {
        crypto::aes128_encrypt_buffer_cbc(ref_output.data(), ref_iv.data(), key_vec.data(), ref_output.size());
    }

    if (circuit_bytes != ref_output) {
        assert(false && "Circuit output doesn't match reference implementation");
        return 1;
    }

    assert(bb::CircuitChecker::check(builder));

    return 0;
}
