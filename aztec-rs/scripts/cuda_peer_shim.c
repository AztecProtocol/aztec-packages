// LD_PRELOAD library that hides direct GPU-to-GPU (peer) access from a program, or logs it.
//
// Why: on some hosts (the 2x A40 RunPod pods of 2026-11-22) CUDA reports peer access between two
// GPUs as supported, yet every byte a direct peer copy delivers is wrong, while the same copy
// staged through host memory is right. ZisK's prover (pil2-proofman 1.4.0-alpha) enables peer
// access whenever CUDA reports it and merges the GPUs' lookup multiplicities with peer copies, so
// one process on several GPUs produces a wrong table and fails the final aggregation. With peer
// access hidden, the driver stages those copies through host memory.
//
// How: ZisK's GPU binaries link the CUDA runtime statically. The runtime dlopens libcuda.so.1, takes
// cuGetProcAddress(_v2) from it with dlsym (which the binaries import from glibc, so this library
// can interpose it), and gets every other driver function through cuGetProcAddress. The wrapper
// hands back its own versions of the peer functions below.
//
//   CUDA_SHIM_NO_P2P=1    cuDeviceCanAccessPeer and the P2P access attribute report 0, so the
//                         program never enables peer access.
//   CUDA_SHIM_LOG_PEER=1  one stderr line per peer copy and per peer-access enable: time, bytes,
//                         source and destination device.
//   CUDA_SHIM_LOG_SYMS=1  one stderr line per driver function the program looks up.
//
// It prints "[cuda-shim] active" once it has wrapped the first lookup; without that line it took
// no effect.
//
// Build: gcc -O2 -shared -fPIC -o cuda_peer_shim.so cuda_peer_shim.c -ldl
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

typedef int CUresult;
typedef int CUdevice;
typedef unsigned long long CUdeviceptr;
typedef void *CUcontext;
typedef void *CUstream;

#define CU_POINTER_ATTRIBUTE_DEVICE_ORDINAL 9
#define CU_DEVICE_P2P_ATTRIBUTE_ACCESS_SUPPORTED 2
// cuGetProcAddress's flag for the per-thread default stream variant, a different driver entry point.
#define CU_GET_PROC_ADDRESS_PER_THREAD_DEFAULT_STREAM 2

typedef void *(*dlsym_fn)(void *, const char *);
typedef CUresult (*gpa_fn)(const char *, void **, int, uint64_t);
typedef CUresult (*gpa2_fn)(const char *, void **, int, uint64_t, int *);
typedef CUresult (*can_fn)(int *, CUdevice, CUdevice);
typedef CUresult (*p2pattr_fn)(int *, int, CUdevice, CUdevice);
typedef CUresult (*peer_async_fn)(CUdeviceptr, CUcontext, CUdeviceptr, CUcontext, size_t, CUstream);
typedef CUresult (*peer_fn)(CUdeviceptr, CUcontext, CUdeviceptr, CUcontext, size_t);
typedef CUresult (*enable_fn)(CUcontext, unsigned int);
typedef CUresult (*ptrattr_fn)(void *, int, CUdeviceptr);

static dlsym_fn real_dlsym;
static gpa_fn real_gpa;
static gpa2_fn real_gpa2;
static can_fn real_can;
static p2pattr_fn real_p2pattr;
static peer_async_fn real_peer_async;
static peer_async_fn real_peer_async_ptsz;
static peer_fn real_peer;
static enable_fn real_enable;
static ptrattr_fn real_ptrattr;
static int no_p2p, log_peer, log_syms, announced;

static double now(void) {
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    return ts.tv_sec + ts.tv_nsec / 1e9;
}

static int ordinal(CUdeviceptr p) {
    int d = -1;
    if (real_ptrattr) real_ptrattr(&d, CU_POINTER_ATTRIBUTE_DEVICE_ORDINAL, p);
    return d;
}

static CUresult my_can(int *can, CUdevice a, CUdevice b) {
    CUresult r = real_can(can, a, b);
    if (log_peer)
        fprintf(stderr, "[cuda-shim] %.3f cuDeviceCanAccessPeer(%d, %d) = %d%s\n", now(), a, b, can ? *can : -1,
                no_p2p ? ", reported as 0" : "");
    if (no_p2p && can) *can = 0;
    return r;
}

static CUresult my_p2pattr(int *v, int attr, CUdevice a, CUdevice b) {
    CUresult r = real_p2pattr(v, attr, a, b);
    if (no_p2p && v && attr == CU_DEVICE_P2P_ATTRIBUTE_ACCESS_SUPPORTED) *v = 0;
    return r;
}

static void log_copy(const char *what, CUdeviceptr dst, CUdeviceptr src, size_t n) {
    fprintf(stderr, "[cuda-shim] %.3f %s %zu bytes gpu %d -> gpu %d\n", now(), what, n, ordinal(src),
            ordinal(dst));
}

static CUresult my_peer_async(CUdeviceptr d, CUcontext dc, CUdeviceptr s, CUcontext sc, size_t n, CUstream st) {
    if (log_peer) log_copy("cuMemcpyPeerAsync", d, s, n);
    return real_peer_async(d, dc, s, sc, n, st);
}

static CUresult my_peer_async_ptsz(CUdeviceptr d, CUcontext dc, CUdeviceptr s, CUcontext sc, size_t n,
                                   CUstream st) {
    if (log_peer) log_copy("cuMemcpyPeerAsync_ptsz", d, s, n);
    return real_peer_async_ptsz(d, dc, s, sc, n, st);
}

static CUresult my_peer(CUdeviceptr d, CUcontext dc, CUdeviceptr s, CUcontext sc, size_t n) {
    if (log_peer) log_copy("cuMemcpyPeer", d, s, n);
    return real_peer(d, dc, s, sc, n);
}

static CUresult my_enable(CUcontext peer, unsigned int flags) {
    CUresult r = real_enable(peer, flags);
    if (log_peer) fprintf(stderr, "[cuda-shim] %.3f cuCtxEnablePeerAccess -> %d\n", now(), r);
    return r;
}

static CUresult my_gpa(const char *sym, void **pfn, int ver, uint64_t flags);
static CUresult my_gpa2(const char *sym, void **pfn, int ver, uint64_t flags, int *status);

// Swaps in the wrappers for the driver functions this library watches; others pass through.
static void substitute(const char *sym, void **pfn, int ver, uint64_t flags) {
    if (!sym || !pfn || !*pfn) return;
    if (!announced) {
        announced = 1;
        fprintf(stderr, "[cuda-shim] active: no_p2p=%d log_peer=%d\n", no_p2p, log_peer);
    }
    if (!real_ptrattr && real_gpa2) real_gpa2("cuPointerGetAttribute", (void **)&real_ptrattr, 12000, 0, NULL);
    if (!real_ptrattr && real_gpa) real_gpa("cuPointerGetAttribute", (void **)&real_ptrattr, 12000, 0);
    // The runtime also looks up cuGetProcAddress itself and uses the answer for every later lookup,
    // which would bypass the wrapper: hand back the wrapper, the 5-argument one from CUDA 12.0 on.
    if (!strcmp(sym, "cuGetProcAddress") || !strcmp(sym, "cuGetProcAddress_v2")) {
        if (ver >= 12000 || !strcmp(sym, "cuGetProcAddress_v2")) {
            real_gpa2 = (gpa2_fn)*pfn;
            *pfn = (void *)my_gpa2;
        } else {
            real_gpa = (gpa_fn)*pfn;
            *pfn = (void *)my_gpa;
        }
        return;
    }
    if (log_syms)
        fprintf(stderr, "[cuda-shim] lookup %s (version %d, flags %llu)\n", sym, ver, (unsigned long long)flags);
    if (!strcmp(sym, "cuDeviceCanAccessPeer")) {
        real_can = (can_fn)*pfn;
        *pfn = (void *)my_can;
    } else if (!strcmp(sym, "cuDeviceGetP2PAttribute")) {
        real_p2pattr = (p2pattr_fn)*pfn;
        *pfn = (void *)my_p2pattr;
    } else if (!strcmp(sym, "cuMemcpyPeerAsync")) {
        if (flags & CU_GET_PROC_ADDRESS_PER_THREAD_DEFAULT_STREAM) {
            real_peer_async_ptsz = (peer_async_fn)*pfn;
            *pfn = (void *)my_peer_async_ptsz;
        } else {
            real_peer_async = (peer_async_fn)*pfn;
            *pfn = (void *)my_peer_async;
        }
    } else if (!strcmp(sym, "cuMemcpyPeer")) {
        real_peer = (peer_fn)*pfn;
        *pfn = (void *)my_peer;
    } else if (!strcmp(sym, "cuCtxEnablePeerAccess")) {
        real_enable = (enable_fn)*pfn;
        *pfn = (void *)my_enable;
    }
}

static CUresult my_gpa(const char *sym, void **pfn, int ver, uint64_t flags) {
    CUresult r = real_gpa(sym, pfn, ver, flags);
    if (r == 0) substitute(sym, pfn, ver, flags);
    return r;
}

static CUresult my_gpa2(const char *sym, void **pfn, int ver, uint64_t flags, int *status) {
    CUresult r = real_gpa2(sym, pfn, ver, flags, status);
    if (r == 0) substitute(sym, pfn, ver, flags);
    return r;
}

static int env_on(const char *name) {
    const char *e = getenv(name);
    return e && e[0] == '1';
}

__attribute__((constructor)) static void init(void) {
    no_p2p = env_on("CUDA_SHIM_NO_P2P");
    log_peer = env_on("CUDA_SHIM_LOG_PEER");
    log_syms = env_on("CUDA_SHIM_LOG_SYMS");
    real_dlsym = (dlsym_fn)dlvsym(RTLD_NEXT, "dlsym", "GLIBC_2.34");
    if (!real_dlsym) real_dlsym = (dlsym_fn)dlvsym(RTLD_NEXT, "dlsym", "GLIBC_2.2.5");
}

void *dlsym(void *handle, const char *name) {
    if (!real_dlsym) init();
    void *p = real_dlsym(handle, name);
    if (!p) return p;
    if (!strcmp(name, "cuGetProcAddress_v2")) {
        real_gpa2 = (gpa2_fn)p;
        return (void *)my_gpa2;
    }
    if (!strcmp(name, "cuGetProcAddress")) {
        real_gpa = (gpa_fn)p;
        return (void *)my_gpa;
    }
    return p;
}
