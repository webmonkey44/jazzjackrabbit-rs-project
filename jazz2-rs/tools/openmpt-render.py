#!/usr/bin/env python3
"""The oracle for the module player: renders a module with the C++ game's libopenmpt (test/linux-dev/lib).

    tools/openmpt-render.py MODULE OUT.f32 SECONDS [RATE] [key=value render params / ctls]...

OUT is interleaved stereo float32 (read_interleaved_float_stereo). Render params by name: interpolation
(OPENMPT_MODULE_RENDER_INTERPOLATIONFILTER_LENGTH), ramping (VOLUMERAMPING_STRENGTH), separation
(STEREOSEPARATION_PERCENT), gain (MASTERGAIN_MILLIBEL), repeat (set_repeat_count); anything else is an openmpt ctl (e.g.
play.at_end=stop). The defaults are libopenmpt's, which the game keeps.
"""
import ctypes, sys, os
lib = ctypes.CDLL(os.environ.get('OPENMPT_LIB') or os.path.expanduser('~/reverse/jazz14Sdl/jj2/test/linux-dev/lib/libopenmpt.so'))
lib.openmpt_module_create_from_memory2.restype = ctypes.c_void_p
lib.openmpt_module_create_from_memory2.argtypes = [ctypes.c_char_p, ctypes.c_size_t] + [ctypes.c_void_p] * 7
lib.openmpt_module_read_interleaved_float_stereo.restype = ctypes.c_size_t
lib.openmpt_module_read_interleaved_float_stereo.argtypes = [ctypes.c_void_p, ctypes.c_int32, ctypes.c_size_t, ctypes.c_void_p]
lib.openmpt_module_set_render_param.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int32]
lib.openmpt_module_ctl_set_text.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_char_p]
lib.openmpt_module_destroy.argtypes = [ctypes.c_void_p]
lib.openmpt_module_set_repeat_count.argtypes = [ctypes.c_void_p, ctypes.c_int32]
PARAMS = {'gain': 1, 'separation': 2, 'interpolation': 3, 'ramping': 4}
path, out, secs = sys.argv[1], sys.argv[2], float(sys.argv[3])
rate = int(sys.argv[4]) if len(sys.argv) > 4 and '=' not in sys.argv[4] else 44100
data = open(path, 'rb').read()
m = lib.openmpt_module_create_from_memory2(data, len(data), None, None, None, None, None, None, None)
if not m:
    sys.exit(f'{path}: not loaded')
for a in sys.argv[4:]:
    if '=' in a:
        k, v = a.split('=', 1)
        if k == 'repeat':
            lib.openmpt_module_set_repeat_count(m, int(v))
        elif k in PARAMS:
            lib.openmpt_module_set_render_param(m, PARAMS[k], int(v))
        else:
            lib.openmpt_module_ctl_set_text(m, k.encode(), v.encode())
total = int(secs * rate)
buf = (ctypes.c_float * (2 * 4096))()
with open(out, 'wb') as f:
    done = 0
    while done < total:
        n = lib.openmpt_module_read_interleaved_float_stereo(m, rate, min(4096, total - done), buf)
        if n == 0:
            break
        f.write(bytes(buf)[:n * 8])
        done += n
lib.openmpt_module_destroy(m)
print(done, 'frames')
