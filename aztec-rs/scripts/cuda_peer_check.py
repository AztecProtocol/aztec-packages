"""Checks that direct GPU-to-GPU (peer) copies deliver the right bytes: copies a 32 MB buffer
between GPU 0 and GPU 1 as ZisK's prover does (cudaMemcpyPeerAsync on a non-blocking stream), with
and without enabling peer access, in both directions, and checks every byte. Prints one line per
direction and mode; "CORRUPT" with peer access enabled is the host fault cuda_peer_shim.c works
around. Needs the CUDA 12 runtime (libcudart.so.12) and two GPUs."""
import ctypes
import ctypes.util
import sys

rt = None
for name in ("libcudart.so.12", "/usr/local/cuda/lib64/libcudart.so.12", ctypes.util.find_library("cudart")):
    if not name:
        continue
    try:
        rt = ctypes.CDLL(name)
        break
    except OSError:
        pass
if rt is None:
    sys.exit("no libcudart.so.12")

BYTES = 32 << 20
PATTERN = 0xAB


def ck(code, what):
    if code != 0:
        sys.exit(f"{what}: CUDA error {code}")


def alloc(dev, fill):
    ck(rt.cudaSetDevice(dev), "cudaSetDevice")
    p = ctypes.c_void_p()
    ck(rt.cudaMalloc(ctypes.byref(p), ctypes.c_size_t(BYTES)), "cudaMalloc")
    ck(rt.cudaMemset(p, fill, ctypes.c_size_t(BYTES)), "cudaMemset")
    ck(rt.cudaDeviceSynchronize(), "cudaDeviceSynchronize")
    return p


def copy_and_check(dst_dev, src_dev, peer):
    src = alloc(src_dev, PATTERN)
    dst = alloc(dst_dev, 0)
    ck(rt.cudaSetDevice(dst_dev), "cudaSetDevice")
    if peer:
        code = rt.cudaDeviceEnablePeerAccess(src_dev, 0)
        if code not in (0, 704):  # 704: cudaErrorPeerAccessAlreadyEnabled
            ck(code, "cudaDeviceEnablePeerAccess")
    stream = ctypes.c_void_p()
    ck(rt.cudaStreamCreateWithFlags(ctypes.byref(stream), 1), "cudaStreamCreateWithFlags")
    ck(rt.cudaMemcpyPeerAsync(dst, dst_dev, src, src_dev, ctypes.c_size_t(BYTES), stream), "cudaMemcpyPeerAsync")
    ck(rt.cudaStreamSynchronize(stream), "cudaStreamSynchronize")
    host = ctypes.create_string_buffer(BYTES)
    ck(rt.cudaMemcpy(host, dst, ctypes.c_size_t(BYTES), 2), "cudaMemcpy D2H")
    good = host.raw.count(bytes([PATTERN]))
    mode = "peer access enabled" if peer else "peer access not enabled"
    verdict = "ok" if good == BYTES else f"CORRUPT: {BYTES - good} of {BYTES} bytes wrong"
    print(f"gpu {src_dev} -> gpu {dst_dev}, {mode}: {verdict}")
    for p, d in ((src, src_dev), (dst, dst_dev)):
        rt.cudaSetDevice(d)
        rt.cudaFree(p)
    if peer:
        rt.cudaSetDevice(dst_dev)
        rt.cudaDeviceDisablePeerAccess(src_dev)


n = ctypes.c_int()
ck(rt.cudaGetDeviceCount(ctypes.byref(n)), "cudaGetDeviceCount")
if n.value < 2:
    sys.exit(f"{n.value} GPU(s): needs two")
for a, b in ((0, 1), (1, 0)):
    can = ctypes.c_int()
    ck(rt.cudaDeviceCanAccessPeer(ctypes.byref(can), a, b), "cudaDeviceCanAccessPeer")
    print(f"cudaDeviceCanAccessPeer({a}, {b}) = {can.value}")
    copy_and_check(a, b, peer=False)
    if can.value:
        copy_and_check(a, b, peer=True)
