// Hide the pointer over a playing video while the controls are hidden (player/commands.rs).
//
// The page's `cursor: none` alone doesn't survive a native full screen Space switch: back on the
// player's Space, AppKit shows the pointer and keeps it up until it moves. So the pointer is also
// hidden natively, and hidden again whenever the window comes back to the front.

#import <Cocoa/Cocoa.h>

// Main thread only.
static BOOL wants_hidden;
static __weak NSWindow *target_window;
static uint64_t reapply_gen;
static NSMutableArray<id<NSObject>> *observers;
static id<NSObject> space_observer;

static BOOL can_hide(NSWindow *window) {
    return window != nil && [NSApp isActive] && [window isKeyWindow] && [window isOnActiveSpace] &&
           NSPointInRect([NSEvent mouseLocation], [window frame]);
}

// Reset first: after a Space switch AppKit can believe the pointer is still hidden and skip it.
static void apply_hide_now(NSWindow *window) {
    if (!wants_hidden || !can_hide(window)) return;
    [NSCursor setHiddenUntilMouseMoves:NO];
    [NSCursor setHiddenUntilMouseMoves:YES];
}

static void show_cursor(void) {
    reapply_gen++;
    [NSCursor setHiddenUntilMouseMoves:NO];
}

// Hide now, and once more when the Space animation has settled, unless the pointer moved since.
static void schedule_reapply(NSWindow *window) {
    uint64_t gen = ++reapply_gen;
    NSPoint saved = [NSEvent mouseLocation];
    apply_hide_now(window);
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(180 * NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
        if (gen == reapply_gen && wants_hidden && NSEqualPoints([NSEvent mouseLocation], saved)) {
            apply_hide_now(target_window);
        }
    });
}

static void remove_observers(void) {
    for (id<NSObject> token in observers) [NSNotificationCenter.defaultCenter removeObserver:token];
    observers = nil;
    if (space_observer) [NSWorkspace.sharedWorkspace.notificationCenter removeObserver:space_observer];
    space_observer = nil;
    target_window = nil;
}

static void install_observers(NSWindow *window) {
    if (!window || (observers && target_window == window)) return;
    remove_observers();
    target_window = window;
    observers = [NSMutableArray array];
    NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
    NSOperationQueue *main = NSOperationQueue.mainQueue;
    void (^reapply)(NSNotification *) = ^(NSNotification *note) {
        (void)note;
        if (wants_hidden) schedule_reapply(target_window);
    };
    void (^show)(NSNotification *) = ^(NSNotification *note) {
        (void)note;
        show_cursor();
    };
    NSArray<NSNotificationName> *back = @[
        NSWindowDidBecomeKeyNotification, NSWindowDidEnterFullScreenNotification, NSWindowDidExitFullScreenNotification
    ];
    for (NSNotificationName name in back) {
        [observers addObject:[center addObserverForName:name object:window queue:main usingBlock:reapply]];
    }
    [observers addObject:[center addObserverForName:NSApplicationDidBecomeActiveNotification
                                             object:nil
                                              queue:main
                                         usingBlock:reapply]];
    [observers addObject:[center addObserverForName:NSWindowDidResignKeyNotification
                                             object:window
                                              queue:main
                                         usingBlock:show]];
    [observers addObject:[center addObserverForName:NSApplicationDidResignActiveNotification
                                             object:nil
                                              queue:main
                                         usingBlock:show]];
    [observers addObject:[center addObserverForName:NSWindowWillCloseNotification
                                             object:window
                                              queue:main
                                         usingBlock:^(NSNotification *note) {
                                             (void)note;
                                             wants_hidden = NO;
                                             show_cursor();
                                             remove_observers();
                                         }]];
    space_observer = [NSWorkspace.sharedWorkspace.notificationCenter
        addObserverForName:NSWorkspaceActiveSpaceDidChangeNotification
                    object:nil
                     queue:main
                usingBlock:^(NSNotification *note) {
                    (void)note;
                    NSWindow *w = target_window;
                    if (wants_hidden && w != nil && [w isOnActiveSpace]) schedule_reapply(w);
                    else show_cursor();
                }];
}

/// Hide the pointer over `nswindow` (1), or show it again (0). Main thread.
void polar_macos_set_cursor_hidden(void *nswindow, int hidden) {
    NSWindow *window = (__bridge NSWindow *)nswindow;
    install_observers(window);
    reapply_gen++;
    wants_hidden = window != nil && hidden != 0;
    if (wants_hidden) apply_hide_now(window);
    else [NSCursor setHiddenUntilMouseMoves:NO];
}
