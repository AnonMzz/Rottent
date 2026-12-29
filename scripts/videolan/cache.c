// Build the macOS VLC module index before signing the bundle. This is the
// libVLC 3 equivalent of vlc-cache-gen.exe, which ships in the Windows ZIP.
#include <dlfcn.h>
#include <stdio.h>

int main(void) {
    if (!dlopen("./lib/libvlccore.dylib", RTLD_NOW | RTLD_GLOBAL)) {
        fprintf(stderr, "%s\n", dlerror());
        return 1;
    }
    void *lib = dlopen("./lib/libvlc.dylib", RTLD_NOW);
    if (!lib) {
        fprintf(stderr, "%s\n", dlerror());
        return 1;
    }
    void *(*create)(int, const char *const *) = dlsym(lib, "libvlc_new");
    void (*release)(void *) = dlsym(lib, "libvlc_release");
    if (!create || !release) return 1;
    const char *args[] = {"--quiet", "--ignore-config", "--reset-plugins-cache"};
    void *instance = create(3, args);
    if (!instance) return 1;
    release(instance);
    return 0;
}
