#include "barretenberg/vm2/common/avm_io.hpp"

#include <vector>

#include "barretenberg/aztec/aztec_constants.hpp"
#include "barretenberg/serialize/msgpack.hpp"
#include "barretenberg/serialize/msgpack_impl.hpp"

namespace bb::avm2 {

/////////////////////////////////////////////////////////
/// Msgpack deserialization
/////////////////////////////////////////////////////////

PublicInputs PublicInputs::from(const std::vector<uint8_t>& data)
{
    PublicInputs inputs;
    msgpack::unpack(reinterpret_cast<const char*>(data.data()), data.size()).get().convert(inputs);
    return inputs;
}

AvmProvingInputs AvmProvingInputs::from(const std::vector<uint8_t>& data)
{
    AvmProvingInputs inputs;
    msgpack::unpack(reinterpret_cast<const char*>(data.data()), data.size()).get().convert(inputs);
    return inputs;
}

AvmFastSimulationInputs AvmFastSimulationInputs::from(const std::vector<uint8_t>& data)
{
    AvmFastSimulationInputs inputs;
    msgpack::unpack(reinterpret_cast<const char*>(data.data()), data.size()).get().convert(inputs);
    return inputs;
}

} // namespace bb::avm2
