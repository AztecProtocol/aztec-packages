file(GLOB_RECURSE VM2_SIM_SOURCE_FILES
  simulation/*.cpp
  common/*.cpp
  tooling/*.cpp
)

list(APPEND VM2_SIM_SOURCE_FILES
  ${CMAKE_CURRENT_SOURCE_DIR}/simulation_helper.cpp
  ${CMAKE_CURRENT_SOURCE_DIR}/avm_sim_api.cpp
  ${CMAKE_CURRENT_SOURCE_DIR}/api_avm.cpp
)

file(GLOB_RECURSE VM2_TEST_SOURCE_FILES *.test.cpp)
file(GLOB_RECURSE VM2_BENCH_SOURCE_FILES *.bench.cpp)
file(GLOB_RECURSE VM2_FUZZERS_SOURCE_FILES *.fuzzer.cpp)

list(FILTER VM2_SIM_SOURCE_FILES EXCLUDE REGEX ".*\\.(test|bench|fuzzer)\\.cpp$")

barretenberg_module_with_sources(
  vm2_sim
  SOURCE_FILES ${VM2_SIM_SOURCE_FILES}
  TEST_SOURCE_FILES ${VM2_TEST_SOURCE_FILES}
  BENCH_SOURCE_FILES ${VM2_BENCH_SOURCE_FILES}
  FUZZERS_SOURCE_FILES ${VM2_FUZZERS_SOURCE_FILES}
  DEPENDENCIES crypto_merkle_tree crypto_blake3s world_state_reference
)

set_target_properties(vm2_sim_objects PROPERTIES POSITION_INDEPENDENT_CODE ON)

# Fixtures shared by the vm2_sim tests and the AVM fuzzer.
file(GLOB VM2_TESTING_SOURCE_FILES testing/*.cpp)
list(FILTER VM2_TESTING_SOURCE_FILES EXCLUDE REGEX ".*\\.(test|bench|fuzzer)\\.cpp$")

barretenberg_module_with_sources(
  vm2_testing
  SOURCE_FILES ${VM2_TESTING_SOURCE_FILES}
  DEPENDENCIES vm2_sim
)

if(TARGET vm2_sim_tests)
  target_link_libraries(vm2_sim_tests PRIVATE vm2_testing vm2_sim)
endif()
