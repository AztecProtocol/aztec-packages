if(FUZZING_AVM)
    # Collect source files
    file(GLOB_RECURSE SOURCE_FILES
        "${CMAKE_CURRENT_SOURCE_DIR}/*.cpp"
    )
    file(GLOB_RECURSE HEADER_FILES
        "${CMAKE_CURRENT_SOURCE_DIR}/*.hpp"
        "${CMAKE_CURRENT_SOURCE_DIR}/*.tcc"
    )
    file(GLOB_RECURSE TEST_SOURCE_FILES "${CMAKE_CURRENT_SOURCE_DIR}/*.test.cpp")
    file(GLOB_RECURSE BENCH_SOURCE_FILES "${CMAKE_CURRENT_SOURCE_DIR}/*.bench.cpp")
    file(GLOB_RECURSE FUZZERS_SOURCE_FILES "${CMAKE_CURRENT_SOURCE_DIR}/*.fuzzer.cpp")

    # Filter out test, bench, fuzzer files, and standalone executables from regular sources
    list(FILTER SOURCE_FILES EXCLUDE REGEX ".*\\.(fuzzer|test|bench)\\.cpp$")
    list(FILTER SOURCE_FILES EXCLUDE REGEX ".*/avm_tx_corpus_analyzer\\.cpp$")

    # Create the avm_fuzzer module with explicit file lists
    barretenberg_module_with_sources(
        avm_fuzzer
        SOURCE_FILES ${SOURCE_FILES}
        HEADER_FILES ${HEADER_FILES}
        TEST_SOURCE_FILES ${TEST_SOURCE_FILES}
        BENCH_SOURCE_FILES ${BENCH_SOURCE_FILES}
        FUZZERS_SOURCE_FILES ${FUZZERS_SOURCE_FILES}
        DEPENDENCIES vm2_testing
    )

    # Corpus analyzer tool (not a fuzzer, a standalone binary)
    # Only build when FUZZING=OFF to avoid linking against instrumented libraries
    if(NOT FUZZING)
        add_executable(avm_tx_corpus_analyzer avm_tx_corpus_analyzer.cpp)
        target_link_libraries(avm_tx_corpus_analyzer avm_fuzzer)
    endif()
endif()
