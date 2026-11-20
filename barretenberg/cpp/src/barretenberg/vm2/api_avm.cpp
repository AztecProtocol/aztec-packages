#include "barretenberg/vm2/api_avm.hpp"

#include <cstdlib>
#include <filesystem>
#include <string>

#include "barretenberg/api/file_io.hpp"
#include "barretenberg/common/log.hpp"
#include "barretenberg/vm2/avm_sim_api.hpp"
#include "barretenberg/vm2/tooling/stats.hpp"

namespace bb {

namespace {

void print_avm_stats()
{
#ifdef AVM_TRACK_STATS
    info("------- STATS -------");
    const auto& stats = ::bb::avm2::Stats::get();
    const int levels = std::getenv("AVM_STATS_DEPTH") != nullptr ? std::stoi(std::getenv("AVM_STATS_DEPTH")) : 2;
    info(stats.to_string(levels));
#endif
}

} // namespace

void avm_simulate(const std::filesystem::path& inputs_path)
{
    // This includes input deserialization as well.
    AVM_TRACK_TIME("command/avm_simulate", {
        avm2::AvmSimAPI avm;
        auto inputs = avm2::AvmSimAPI::ProvingInputs::from(read_file(inputs_path));
        avm.simulate_with_hinted_dbs(inputs);
    });

    print_avm_stats();
}

} // namespace bb
