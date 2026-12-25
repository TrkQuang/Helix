/* Minimal MSVC C shim for WGL_NV_DX_interop so Rust keeps zero std::mem::transmute. */
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <GL/gl.h>
#include <stdint.h>

typedef HANDLE (WINAPI *PFN_wglDXOpenDeviceNV)(void *dxDevice);
typedef BOOL   (WINAPI *PFN_wglDXCloseDeviceNV)(HANDLE hDevice);
typedef BOOL   (WINAPI *PFN_wglDXSetResourceShareHandleNV)(void *dxObject, HANDLE shareHandle);
typedef HANDLE (WINAPI *PFN_wglDXRegisterObjectNV)(HANDLE hDevice, void *dxObject, GLuint name, GLenum type, GLenum access);
typedef BOOL   (WINAPI *PFN_wglDXUnregisterObjectNV)(HANDLE hDevice, HANDLE hObject);
typedef BOOL   (WINAPI *PFN_wglDXLockObjectsNV)(HANDLE hDevice, GLint count, HANDLE *hObjects);
typedef BOOL   (WINAPI *PFN_wglDXUnlockObjectsNV)(HANDLE hDevice, GLint count, HANDLE *hObjects);

static PFN_wglDXOpenDeviceNV              fn_open_dev = NULL;
static PFN_wglDXCloseDeviceNV             fn_close_dev = NULL;
static PFN_wglDXSetResourceShareHandleNV  fn_set_share = NULL;
static PFN_wglDXRegisterObjectNV          fn_reg_obj = NULL;
static PFN_wglDXUnregisterObjectNV        fn_unreg_obj = NULL;
static PFN_wglDXLockObjectsNV             fn_lock_objs = NULL;
static PFN_wglDXUnlockObjectsNV           fn_unlock_objs = NULL;

static int load_wgl_dx_procs(void) {
    if (fn_reg_obj && fn_lock_objs && fn_unlock_objs && fn_unreg_obj) {
        return 1;
    }
    if (!wglGetCurrentContext()) {
        return 0;
    }
    fn_open_dev    = (PFN_wglDXOpenDeviceNV)wglGetProcAddress("wglDXOpenDeviceNV");
    fn_close_dev   = (PFN_wglDXCloseDeviceNV)wglGetProcAddress("wglDXCloseDeviceNV");
    fn_set_share   = (PFN_wglDXSetResourceShareHandleNV)wglGetProcAddress("wglDXSetResourceShareHandleNV");
    fn_reg_obj     = (PFN_wglDXRegisterObjectNV)wglGetProcAddress("wglDXRegisterObjectNV");
    fn_unreg_obj   = (PFN_wglDXUnregisterObjectNV)wglGetProcAddress("wglDXUnregisterObjectNV");
    fn_lock_objs   = (PFN_wglDXLockObjectsNV)wglGetProcAddress("wglDXLockObjectsNV");
    fn_unlock_objs = (PFN_wglDXUnlockObjectsNV)wglGetProcAddress("wglDXUnlockObjectsNV");
    return (fn_reg_obj && fn_lock_objs && fn_unlock_objs && fn_unreg_obj) ? 1 : 0;
}

int32_t helix_wgl_dx_interop_available(void) {
    return load_wgl_dx_procs();
}

void *helix_wgl_dx_open_device(void *d3d11_device) {
    if (!d3d11_device || !load_wgl_dx_procs() || !fn_open_dev) {
        return NULL;
    }
    return fn_open_dev(d3d11_device);
}

int32_t helix_wgl_dx_close_device(void *interop_dev) {
    if (!interop_dev || !load_wgl_dx_procs() || !fn_close_dev) {
        return 0;
    }
    return fn_close_dev(interop_dev) ? 1 : 0;
}

int32_t helix_wgl_dx_set_resource_share_handle(void *d3d11_tex, void *share_handle) {
    if (!d3d11_tex || !share_handle || !load_wgl_dx_procs() || !fn_set_share) {
        return 0;
    }
    return fn_set_share(d3d11_tex, share_handle) ? 1 : 0;
}

void *helix_wgl_dx_register_object(
    void *interop_dev,
    void *d3d11_tex,
    uint32_t gl_name,
    uint32_t gl_target,
    uint32_t access
) {
    if (!interop_dev || !d3d11_tex || !load_wgl_dx_procs() || !fn_reg_obj) {
        return NULL;
    }
    return fn_reg_obj(interop_dev, d3d11_tex, (GLuint)gl_name, (GLenum)gl_target, (GLenum)access);
}

int32_t helix_wgl_dx_unregister_object(void *interop_dev, void *interop_obj) {
    if (!interop_dev || !interop_obj || !load_wgl_dx_procs() || !fn_unreg_obj) {
        return 0;
    }
    return fn_unreg_obj(interop_dev, interop_obj) ? 1 : 0;
}

int32_t helix_wgl_dx_lock_object(void *interop_dev, void *interop_obj) {
    if (!interop_dev || !interop_obj || !load_wgl_dx_procs() || !fn_lock_objs) {
        return 0;
    }
    HANDLE h = (HANDLE)interop_obj;
    return fn_lock_objs(interop_dev, 1, &h) ? 1 : 0;
}

int32_t helix_wgl_dx_unlock_object(void *interop_dev, void *interop_obj) {
    if (!interop_dev || !interop_obj || !load_wgl_dx_procs() || !fn_unlock_objs) {
        return 0;
    }
    HANDLE h = (HANDLE)interop_obj;
    return fn_unlock_objs(interop_dev, 1, &h) ? 1 : 0;
}
