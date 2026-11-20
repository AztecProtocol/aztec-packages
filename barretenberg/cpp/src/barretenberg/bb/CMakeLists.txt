if (NOT(FUZZING))
    add_executable(
        bb
        main.cpp
        cli.cpp
        curve_constants.cpp
    )
    target_link_libraries(
        bb
        PRIVATE
        barretenberg
        api
        circuit_checker
        ${TRACY_LIBS}
        libdeflate::libdeflate_static
        tracy_mem
    )
    # Link avm_transpiler when library is provided
    if(AVM_TRANSPILER_LIB)
        target_link_libraries(bb PRIVATE avm_transpiler)
    endif()
    if(NOT WASM AND NOT BB_LITE)
        target_link_libraries(bb PRIVATE ipc_runtime)
        # The native builds that carry bb-avm-sim also give bb the one-shot avm_simulate command.
        target_link_libraries(bb PRIVATE vm2_sim)
        target_compile_definitions(bb PRIVATE BB_AVM_SIMULATE)
    endif()
    if(ENABLE_STACKTRACES)
        target_link_libraries(
            bb
            PUBLIC
            Backward::Interface
        )
        target_link_options(
            bb
            PRIVATE
            -ldw -lelf
        )
    endif()
endif()
