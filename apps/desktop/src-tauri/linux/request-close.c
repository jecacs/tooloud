/* Test-only WM close for the isolated Song WebDriver editor. */
#define _POSIX_C_SOURCE 200809L
#include <X11/Xatom.h>
#include <X11/Xlib.h>
#include <X11/Xutil.h>
#include <errno.h>
#include <limits.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static bool setting(const char *name, const char *expected) {
    const char *value = getenv(name);
    return value != NULL && strcmp(value, expected) == 0;
}

static bool absent(const char *path) {
    struct stat status;
    return lstat(path, &status) == -1 && errno == ENOENT;
}

static bool private_socket(const char *path) {
    struct stat status;
    return lstat(path, &status) == 0 && S_ISSOCK(status.st_mode) && status.st_uid == getuid();
}

static bool isolated_display(void) {
    struct stat status;
    if (!setting("TOO_LOUD_WEBVIEW_KEYS", "webdriver") || !setting("XDG_RUNTIME_DIR", "/run/too-loud") ||
        !setting("WAYLAND_DISPLAY", "outer") || !setting("GDK_BACKEND", "x11") ||
        !setting("LIBGL_ALWAYS_SOFTWARE", "1") || !setting("WEBKIT_DISABLE_DMABUF_RENDERER", "1") ||
        getenv("WAYLAND_SOCKET") != NULL || getenv("XAUTHORITY") != NULL || !absent("/dev/dri") ||
        !absent("/dev/snd") || !absent("/dev/input") || lstat("/run/too-loud", &status) != 0 ||
        !S_ISDIR(status.st_mode) || status.st_uid != getuid() || (status.st_mode & 0777) != 0700 ||
        !private_socket("/run/too-loud/outer")) {
        return false;
    }

    const char *marker = "/run/too-loud/x-display";
    if (lstat(marker, &status) != 0 || !S_ISREG(status.st_mode) || status.st_uid != getuid()) {
        return false;
    }
    FILE *file = fopen(marker, "r");
    if (file == NULL) {
        return false;
    }
    /* A display number is at most ten decimal digits followed by a newline. */
    char number[12];
    size_t length = fread(number, 1, sizeof(number), file);
    bool complete = feof(file) && !ferror(file);
    fclose(file);
    if (!complete || length < 2 || number[length - 1] != '\n' || (length > 2 && number[0] == '0')) {
        return false;
    }
    number[length - 1] = '\0';
    if (strspn(number, "0123456789") != length - 1) {
        return false;
    }
    char display[sizeof(number) + 1];
    char socket[sizeof("/tmp/.X11-unix/X") + sizeof(number)];
    snprintf(display, sizeof(display), ":%s", number);
    snprintf(socket, sizeof(socket), "/tmp/.X11-unix/X%s", number);
    return setting("DISPLAY", display) && private_socket(socket);
}

static long pid_number(const char *text) {
    char *end;
    errno = 0;
    long pid = strtol(text, &end, 10);
    return errno == 0 && *text >= '1' && *text <= '9' && *end == '\0' && pid <= INT_MAX ? pid : 0;
}

static bool has_parent(long pid, long expected) {
    char path[64];
    snprintf(path, sizeof(path), "/proc/%ld/status", pid);
    FILE *file = fopen(path, "r");
    if (file == NULL) {
        return false;
    }
    char line[256];
    long parent = 0;
    while (fgets(line, sizeof(line), file) != NULL) {
        if (sscanf(line, "PPid: %ld", &parent) == 1) {
            break;
        }
    }
    fclose(file);
    return parent == expected;
}

static bool owns_editor(long driver, long editor, const char *binary) {
    char path[64];
    char executable[PATH_MAX];
    snprintf(path, sizeof(path), "/proc/%ld/exe", editor);
    ssize_t length = readlink(path, executable, sizeof(executable) - 1);
    if (length < 0 || length == sizeof(executable) - 1) {
        return false;
    }
    executable[length] = '\0';
    return strcmp(executable, binary) == 0 && has_parent(driver, getppid()) && has_parent(editor, driver);
}

static bool is_editor_window(Display *display, Window window, Atom pid_atom, long editor) {
    XWindowAttributes attributes;
    if (!XGetWindowAttributes(display, window, &attributes) || attributes.map_state != IsViewable ||
        attributes.class != InputOutput || attributes.override_redirect) {
        return false;
    }

    Atom type;
    int format;
    unsigned long count, remaining;
    unsigned char *data = NULL;
    int result = XGetWindowProperty(display, window, pid_atom, 0, 1, False, XA_CARDINAL, &type, &format, &count,
                                    &remaining, &data);
    bool owned = result == Success && type == XA_CARDINAL && format == 32 && count == 1 && remaining == 0 &&
                 data != NULL && *(const unsigned long *)data == (unsigned long)editor;
    if (data != NULL) {
        XFree(data);
    }
    if (!owned) {
        return false;
    }

    char *title = NULL;
    bool named = XFetchName(display, window, &title) && title != NULL && strcmp(title, "Too Loud") == 0;
    if (title != NULL) {
        XFree(title);
    }
    return named;
}

static Window find_editor_window(Display *display, long editor) {
    Atom pid_atom = XInternAtom(display, "_NET_WM_PID", True);
    Window root, parent, *children = NULL;
    unsigned int count;
    /* The software harness runs rootful XWayland without an inner window manager. */
    if (pid_atom == None || !XQueryTree(display, DefaultRootWindow(display), &root, &parent, &children, &count)) {
        return None;
    }
    Window target = None;
    for (unsigned int index = 0; index < count; index++) {
        if (!is_editor_window(display, children[index], pid_atom, editor)) {
            continue;
        }
        if (target != None) {
            target = None;
            break;
        }
        target = children[index];
    }
    if (children != NULL) {
        XFree(children);
    }
    return target;
}

static bool supports_close(Display *display, Window target, Atom close) {
    Atom *protocols = NULL;
    int count;
    if (!XGetWMProtocols(display, target, &protocols, &count)) {
        return false;
    }
    bool supported = false;
    for (int index = 0; index < count; index++) {
        if (protocols[index] == close) {
            supported = true;
            break;
        }
    }
    XFree(protocols);
    return supported;
}

static bool x_error;

static int record_x_error(Display *display, XErrorEvent *event) {
    (void)display;
    fprintf(stderr, "X11 error %u while checking or closing the isolated editor\n", event->error_code);
    x_error = true;
    return 0;
}

int main(int argc, char **argv) {
    if (!isolated_display()) {
        fputs("Refusing to open X11 outside headless.sh --software\n", stderr);
        return EXIT_FAILURE;
    }
    if (argc != 4) {
        fputs("Expected the test's WebDriver PID, editor PID and editor executable\n", stderr);
        return EXIT_FAILURE;
    }
    long driver = pid_number(argv[1]);
    long editor = pid_number(argv[2]);
    if (driver == 0 || editor == 0 || !owns_editor(driver, editor, argv[3])) {
        fputs("The editor is not the expected executable under this test's WebDriver\n", stderr);
        return EXIT_FAILURE;
    }

    XSetErrorHandler(record_x_error);
    Display *display = XOpenDisplay(NULL);
    if (display == NULL) {
        fputs("Could not connect to the isolated X11 socket\n", stderr);
        return EXIT_FAILURE;
    }

    Window target = find_editor_window(display, editor);
    Atom protocols = XInternAtom(display, "WM_PROTOCOLS", True);
    Atom close = XInternAtom(display, "WM_DELETE_WINDOW", True);
    bool sent = false;
    if (target != None && protocols != None && close != None && supports_close(display, target, close) && !x_error &&
        owns_editor(driver, editor, argv[3])) {
        XEvent request = {0};
        request.xclient.type = ClientMessage;
        request.xclient.display = display;
        request.xclient.window = target;
        request.xclient.message_type = protocols;
        request.xclient.format = 32;
        request.xclient.data.l[0] = (long)close;
        request.xclient.data.l[1] = CurrentTime;
        sent = XSendEvent(display, target, False, NoEventMask, &request) != 0;
        XSync(display, False);
    }
    XCloseDisplay(display);
    if (!sent || x_error) {
        fputs("No close was confirmed for a unique, visible Too Loud window owned by the test editor\n", stderr);
        return EXIT_FAILURE;
    }
    return EXIT_SUCCESS;
}
