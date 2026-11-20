#pragma once
#include <filesystem>

namespace bb {

/**
 * @brief Simulates an public transaction
 *
 * @param inputs_path Path to the file containing the serialised avm inputs
 */
// FIXME(fcarreiro): The inputs should not need to be the PROVING inputs.
void avm_simulate(const std::filesystem::path& inputs_path);

} // namespace bb
