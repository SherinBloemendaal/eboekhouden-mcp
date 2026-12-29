// Loaded into the debug app by pictures.sh, never part of it: after EB_MCP_PICTURE_AFTER seconds it writes a picture of the
// window with its sheet, panel or messages to EB_MCP_PICTURE and ends the app. An app may picture its own windows without the
// right to record the screen.
#import <AppKit/AppKit.h>
#import <dlfcn.h>
#import <objc/runtime.h>

// A window looks as in use, whatever has the keyboard on this Mac.
static BOOL inUse(NSWindow *self, SEL _cmd) { return self.isVisible && !self.attachedSheet; }
static BOOL inFront(NSApplication *self, SEL _cmd) { return YES; }

static NSWindow *chosen(void) {
    const char *title = getenv("EB_MCP_PICTURE_WINDOW");
    NSWindow *best = nil;
    for (NSWindow *window in NSApp.windows) {
        if (!window.isVisible || window.sheetParent) continue;
        if (title) {
            if ([window.title isEqual:@(title)]) return window;
        } else if (window.frame.size.width > best.frame.size.width) best = window;
    }
    return best;
}

// Again and again in the first second: SwiftUI gives the window the size it had last time, and one with a sheet does not change
// its size any more.
static void size(int left) {
    NSWindow *window = chosen();
    NSRect screen = NSScreen.screens.firstObject.visibleFrame;
    NSSize wanted = NSSizeFromString(@(getenv("EB_MCP_PICTURE_SIZE") ?: "{1200, 760}"));
    NSRect frame = NSMakeRect(NSMinX(screen), NSMaxY(screen) - wanted.height, wanted.width, wanted.height);
    if (window && !NSEqualRects(window.frame, frame)) [window setFrame:frame display:YES];
    if (left > 0) dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 50), dispatch_get_main_queue(), ^{ size(left - 1); });
}

static void take(void) {
    NSWindow *window = chosen();
    CGFloat top = NSMaxY(NSScreen.screens.firstObject.frame);
    CGRect area = CGRectMake(window.frame.origin.x, top - NSMaxY(window.frame), window.frame.size.width, window.frame.size.height);
    CFMutableArrayRef ids = CFArrayCreateMutable(NULL, 0, NULL);
    for (NSWindow *other in NSApp.orderedWindows) {
        if (other != window && (other.sheetParent == window || other.parentWindow == window)) CFArrayAppendValue(ids, (void *)(uintptr_t)other.windowNumber);
    }
    CFArrayAppendValue(ids, (void *)(uintptr_t)window.windowNumber);
    // Not in the SDK of macOS 26 any more, and still in the system. ScreenCaptureKit asks for a right a runner cannot give.
    CGImageRef (*make)(CGRect, CFArrayRef, uint32_t) = dlsym(RTLD_DEFAULT, "CGWindowListCreateImageFromArray");
    CGImageRef image = window && make ? make(area, ids, 1 /* without the shadow */) : NULL;
    NSData *png = image ? [[[NSBitmapImageRep alloc] initWithCGImage:image] representationUsingType:NSBitmapImageFileTypePNG properties:@{}] : nil;
    BOOL written = [png writeToFile:@(getenv("EB_MCP_PICTURE")) atomically:YES];
    if (!written) fprintf(stderr, "no picture\n");
    _exit(written ? 0 : 1);
}

__attribute__((constructor)) static void begin(void) {
    // Only the app itself, not a program it starts.
    unsetenv("DYLD_INSERT_LIBRARIES");
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 2), dispatch_get_main_queue(), ^{
        class_replaceMethod(NSWindow.class, @selector(isKeyWindow), (IMP)inUse, "c@:");
        class_replaceMethod(NSWindow.class, @selector(isMainWindow), (IMP)inUse, "c@:");
        class_replaceMethod(NSApplication.class, @selector(isActive), (IMP)inFront, "c@:");
        [NSNotificationCenter.defaultCenter postNotificationName:NSApplicationDidBecomeActiveNotification object:NSApp];
        [NSNotificationCenter.defaultCenter postNotificationName:NSWindowDidBecomeKeyNotification object:chosen()];
        [NSNotificationCenter.defaultCenter postNotificationName:NSWindowDidBecomeMainNotification object:chosen()];
        NSString *look = @(getenv("EB_MCP_PICTURE_LOOK") ?: "light");
        NSApp.appearance = [NSAppearance appearanceNamed:[look isEqual:@"dark"] ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
    });
    if (!getenv("EB_MCP_PICTURE_WINDOW")) dispatch_async(dispatch_get_main_queue(), ^{ size(50); });
    double after = atof(getenv("EB_MCP_PICTURE_AFTER") ?: "3");
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(after * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{ take(); });
    // Beside the main queue, so an app that hangs ends too.
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)((after + 15) * NSEC_PER_SEC)), dispatch_get_global_queue(QOS_CLASS_DEFAULT, 0), ^{
        fprintf(stderr, "took too long\n");
        _exit(1);
    });
}
