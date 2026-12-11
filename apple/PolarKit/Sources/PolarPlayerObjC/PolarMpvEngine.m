#import "PolarMpvEngine.h"

#import <OpenGLES/EAGL.h>
#import <OpenGLES/ES3/gl.h>
#import <QuartzCore/QuartzCore.h>
#include <dlfcn.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#pragma clang diagnostic ignored "-Wdeprecated-declarations" // OpenGL ES is still what libmpv's render API uses on iOS.

// --- Runtime-dlopen slice of mpv/client.h, render.h, render_gl.h ---

typedef struct mpv_handle mpv_handle;
typedef struct mpv_render_context mpv_render_context;

typedef struct {
    int type;
    void *data;
} mpv_render_param;

typedef struct {
    void *(*get_proc_address)(void *ctx, const char *name);
    void *get_proc_address_ctx;
} mpv_opengl_init_params;

typedef struct {
    int fbo;
    int w;
    int h;
    int internal_format;
} mpv_opengl_fbo;

enum {
    MPV_RENDER_PARAM_INVALID = 0,
    MPV_RENDER_PARAM_API_TYPE = 1,
    MPV_RENDER_PARAM_OPENGL_INIT_PARAMS = 2,
    MPV_RENDER_PARAM_OPENGL_FBO = 3,
    MPV_RENDER_PARAM_FLIP_Y = 4,
};

enum {
    MPV_FORMAT_NONE = 0,
    MPV_FORMAT_STRING = 1,
    MPV_FORMAT_FLAG = 3,
    MPV_FORMAT_INT64 = 4,
    MPV_FORMAT_DOUBLE = 5,
    MPV_FORMAT_NODE = 6,
    MPV_FORMAT_NODE_ARRAY = 7,
    MPV_FORMAT_NODE_MAP = 8,
};

enum {
    MPV_EVENT_NONE = 0,
    MPV_EVENT_SHUTDOWN = 1,
    MPV_EVENT_COMMAND_REPLY = 5,
    MPV_EVENT_START_FILE = 6,
    MPV_EVENT_END_FILE = 7,
    MPV_EVENT_FILE_LOADED = 8,
    MPV_EVENT_PROPERTY_CHANGE = 22,
};

enum {
    MPV_END_FILE_REASON_EOF = 0,
    MPV_END_FILE_REASON_STOP = 2,
    MPV_END_FILE_REASON_QUIT = 3,
    MPV_END_FILE_REASON_ERROR = 4,
    MPV_END_FILE_REASON_REDIRECT = 5,
};

struct mpv_node_list;

typedef struct mpv_node {
    union {
        char *string;
        int flag;
        int64_t int64;
        double double_;
        struct mpv_node_list *list;
    } u;
    int format;
} mpv_node;

typedef struct mpv_node_list {
    int num;
    mpv_node *values;
    char **keys;
} mpv_node_list;

typedef struct mpv_event {
    int event_id;
    int error;
    uint64_t reply_userdata;
    void *data;
} mpv_event;

typedef struct mpv_event_property {
    const char *name;
    int format;
    void *data;
} mpv_event_property;

typedef struct mpv_event_start_file {
    int64_t playlist_entry_id;
} mpv_event_start_file;

typedef struct mpv_event_command {
    mpv_node result;
} mpv_event_command;

typedef struct mpv_event_end_file {
    int reason;
    int error;
    int64_t playlist_entry_id;
    int64_t playlist_insert_id;
    int playlist_insert_num_entries;
} mpv_event_end_file;

static int64_t polar_extract_playlist_entry_id(const mpv_node *node) {
    if (!node || node->format != MPV_FORMAT_NODE_MAP || !node->u.list) return 0;
    mpv_node_list *list = node->u.list;
    if (!list->keys || !list->values || list->num <= 0) return 0;
    for (int i = 0; i < list->num; i++) {
        if (list->keys[i] && strcmp(list->keys[i], "playlist_entry_id") == 0 &&
            list->values[i].format == MPV_FORMAT_INT64) {
            return list->values[i].u.int64;
        }
    }
    return 0;
}

typedef struct {
    mpv_handle *(*create)(void);
    int (*set_option_string)(mpv_handle *, const char *, const char *);
    int (*set_option)(mpv_handle *, const char *, int, void *);
    int (*set_property)(mpv_handle *, const char *, int, void *);
    int (*set_property_async)(mpv_handle *, uint64_t, const char *, int, void *);
    int (*set_property_string)(mpv_handle *, const char *, const char *);
    char *(*get_property_string)(mpv_handle *, const char *);
    void (*free_mem)(void *);
    int (*initialize)(mpv_handle *);
    void (*terminate_destroy)(mpv_handle *);
    const char *(*error_string)(int);
    int (*command_async)(mpv_handle *, uint64_t, const char **);
    int (*observe_property)(mpv_handle *, uint64_t, const char *, int);
    void (*set_wakeup_callback)(mpv_handle *, void (*)(void *), void *);
    mpv_event *(*wait_event)(mpv_handle *, double);
    int (*render_create)(mpv_render_context **, mpv_handle *, mpv_render_param *);
    void (*render_set_update_callback)(mpv_render_context *, void (*)(void *), void *);
    uint64_t (*render_update)(mpv_render_context *);
    int (*render_render)(mpv_render_context *, mpv_render_param *);
    void (*render_report_swap)(mpv_render_context *);
    void (*render_free)(mpv_render_context *);
} PolarMpvSymbols;

static PolarMpvSymbols g_mpv;
static void *g_libmpv = NULL;
static pthread_mutex_t g_libmpv_lock = PTHREAD_MUTEX_INITIALIZER;

static NSError *polar_mpv_error(NSString *message) {
    return [NSError errorWithDomain:@"app.getpolar.mpv"
                               code:1
                           userInfo:@{NSLocalizedDescriptionKey: message}];
}

static BOOL polar_load_libmpv(NSString *path, NSError **error) {
    pthread_mutex_lock(&g_libmpv_lock);
    if (g_libmpv != NULL) {
        pthread_mutex_unlock(&g_libmpv_lock);
        return YES;
    }
    void *h = dlopen(path.fileSystemRepresentation, RTLD_NOW | RTLD_LOCAL);
    if (!h) {
        const char *e = dlerror();
        if (error) *error = polar_mpv_error([NSString stringWithFormat:@"dlopen failed: %s", e ? e : "unknown"]);
        pthread_mutex_unlock(&g_libmpv_lock);
        return NO;
    }
#define LOAD_SYM(field, sym)                                                                                         \
    do {                                                                                                             \
        void *p = dlsym(h, sym);                                                                                     \
        if (!p) {                                                                                                    \
            dlclose(h);                                                                                              \
            if (error) *error = polar_mpv_error([NSString stringWithFormat:@"Libmpv lacks symbol %s", sym]);         \
            pthread_mutex_unlock(&g_libmpv_lock);                                                                    \
            return NO;                                                                                               \
        }                                                                                                            \
        *(void **)&g_mpv.field = p;                                                                                  \
    } while (0)

    LOAD_SYM(create, "mpv_create");
    LOAD_SYM(set_option_string, "mpv_set_option_string");
    LOAD_SYM(set_option, "mpv_set_option");
    LOAD_SYM(set_property, "mpv_set_property");
    LOAD_SYM(set_property_string, "mpv_set_property_string");
    LOAD_SYM(initialize, "mpv_initialize");
    LOAD_SYM(terminate_destroy, "mpv_terminate_destroy");
    LOAD_SYM(error_string, "mpv_error_string");
    LOAD_SYM(command_async, "mpv_command_async");
    LOAD_SYM(observe_property, "mpv_observe_property");
    LOAD_SYM(set_wakeup_callback, "mpv_set_wakeup_callback");
    LOAD_SYM(wait_event, "mpv_wait_event");
    LOAD_SYM(render_create, "mpv_render_context_create");
    LOAD_SYM(render_set_update_callback, "mpv_render_context_set_update_callback");
    LOAD_SYM(render_update, "mpv_render_context_update");
    LOAD_SYM(render_render, "mpv_render_context_render");
    LOAD_SYM(render_report_swap, "mpv_render_context_report_swap");
    LOAD_SYM(render_free, "mpv_render_context_free");
#undef LOAD_SYM

    // Optional helpers (standard in libmpv >= 1.0).
    *(void **)&g_mpv.set_property_async = dlsym(h, "mpv_set_property_async");
    *(void **)&g_mpv.get_property_string = dlsym(h, "mpv_get_property_string");
    *(void **)&g_mpv.free_mem = dlsym(h, "mpv_free");

    g_libmpv = h;
    pthread_mutex_unlock(&g_libmpv_lock);
    return YES;
}

static void *polar_gl_proc_address(void *ctx, const char *name) {
    (void)ctx;
    static void *gl = NULL;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        gl = dlopen("/System/Library/Frameworks/OpenGLES.framework/OpenGLES", RTLD_LAZY | RTLD_LOCAL);
    });
    return gl ? dlsym(gl, name) : NULL;
}

// --- Standalone OpenGL ES render surface view ---

@class PolarMpvSurfaceView;

@interface PolarMpvDisplayTick : NSObject
@property (nonatomic, weak) PolarMpvSurfaceView *view;
@end

/// Defers OpenGL ES render-context & framebuffer destruction until the app returns to the foreground
/// so iOS never kills the process (`gpus_ReturnNotPermittedKillClient`) and libmpv never frees an
/// OpenGL render context without a current `EAGLContext`.
@interface PolarMpvDeferredGLCleanup : NSObject
- (instancetype)initWithContext:(EAGLContext *)ctx
                         render:(mpv_render_context *)rctx
                            fbo:(GLuint)fbo
                          color:(GLuint)color
                          queue:(dispatch_queue_t)queue
                         glLock:(NSLock *)glLock
                     completion:(nullable dispatch_block_t)completion;
- (void)addCompletion:(nullable dispatch_block_t)completion;
- (void)schedule;
@end

@implementation PolarMpvDeferredGLCleanup {
    EAGLContext *_ctx;
    mpv_render_context *_rctx;
    GLuint _fbo;
    GLuint _color;
    dispatch_queue_t _queue;
    NSLock *_glLock;
    NSMutableArray<dispatch_block_t> *_completions;
    BOOL _glFreed;
    PolarMpvDeferredGLCleanup *_keepAlive;
    NSArray<id<NSObject>> *_observers;
    atomic_bool _attempting;
}

- (instancetype)initWithContext:(EAGLContext *)ctx
                         render:(mpv_render_context *)rctx
                            fbo:(GLuint)fbo
                          color:(GLuint)color
                          queue:(dispatch_queue_t)queue
                         glLock:(NSLock *)glLock
                     completion:(nullable dispatch_block_t)completion {
    if ((self = [super init])) {
        _ctx = ctx;
        _rctx = rctx;
        _fbo = fbo;
        _color = color;
        _queue = queue;
        _glLock = glLock;
        _completions = [NSMutableArray new];
        if (completion) {
            [_completions addObject:[completion copy]];
        }
        _glFreed = NO;
        atomic_store(&_attempting, false);
    }
    return self;
}

- (void)addCompletion:(nullable dispatch_block_t)completion {
    if (!completion) return;
    BOOL alreadyFreed = NO;
    [_glLock lock];
    if (_glFreed) {
        alreadyFreed = YES;
    } else {
        [_completions addObject:[completion copy]];
    }
    [_glLock unlock];
    if (alreadyFreed) {
        completion();
    }
}

- (void)schedule {
    [self scheduleWithImmediateCheck:YES];
}

- (void)scheduleWithImmediateCheck:(BOOL)checkNow {
    _keepAlive = self;
    dispatch_block_t registerBlock = ^{
        if (atomic_load(&self->_attempting)) return;
        if (checkNow && UIApplication.sharedApplication.applicationState == UIApplicationStateActive) {
            [self completeNow];
            return;
        }
        if (self->_observers.count == 0) {
            NSNotificationCenter *nc = NSNotificationCenter.defaultCenter;
            __weak PolarMpvDeferredGLCleanup *weakSelf = self;
            // Only resume deferred OpenGL ES cleanup once the app is fully active so we never
            // execute GL commands during `WillEnterForeground` while `applicationState == .background`.
            id<NSObject> obs = [nc addObserverForName:UIApplicationDidBecomeActiveNotification
                                               object:nil
                                                queue:NSOperationQueue.mainQueue
                                           usingBlock:^(__unused NSNotification *note) {
                                               [weakSelf completeNow];
                                           }];
            self->_observers = @[obs];
        }
        if (checkNow && UIApplication.sharedApplication.applicationState == UIApplicationStateActive) {
            [self completeNow];
        } else if (!checkNow && UIApplication.sharedApplication.applicationState == UIApplicationStateActive) {
            // Transient foreground `setCurrentContext:` failure: retry gently after a short delay
            // without tight-looping.
            __weak PolarMpvDeferredGLCleanup *weakSelf = self;
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(200 * NSEC_PER_MSEC)),
                           dispatch_get_main_queue(), ^{
                               if (UIApplication.sharedApplication.applicationState == UIApplicationStateActive) {
                                   [weakSelf completeNow];
                               }
                           });
        }
    };
    if (NSThread.isMainThread) {
        registerBlock();
    } else {
        dispatch_async(dispatch_get_main_queue(), registerBlock);
    }
}

- (void)completeNow {
    if (UIApplication.sharedApplication.applicationState == UIApplicationStateBackground) {
        return;
    }
    if (atomic_exchange(&_attempting, true)) return;
    NSArray<id<NSObject>> *obs = _observers;
    _observers = nil;
    if (obs.count > 0) {
        NSNotificationCenter *nc = NSNotificationCenter.defaultCenter;
        for (id<NSObject> o in obs) {
            [nc removeObserver:o];
        }
    }
    dispatch_async(_queue, ^{
        [self->_glLock lock];
        BOOL hasCtx = [EAGLContext setCurrentContext:self->_ctx];
        if (hasCtx) {
            if (self->_rctx) {
                g_mpv.render_set_update_callback(self->_rctx, NULL, NULL);
                g_mpv.render_free(self->_rctx);
                self->_rctx = NULL;
            }
            if (self->_fbo) {
                glDeleteFramebuffers(1, &self->_fbo);
                glDeleteRenderbuffers(1, &self->_color);
                self->_fbo = 0;
                self->_color = 0;
            }
            glFinish();
            [EAGLContext setCurrentContext:nil];
            self->_glFreed = YES;
            NSArray<dispatch_block_t> *pending = [self->_completions copy];
            [self->_completions removeAllObjects];
            [self->_glLock unlock];
            for (dispatch_block_t done in pending) {
                done();
            }
            self->_keepAlive = nil;
            return;
        }
        BOOL stillNeedsGL = (self->_rctx != NULL || self->_fbo != 0);
        if (!stillNeedsGL) {
            self->_glFreed = YES;
            NSArray<dispatch_block_t> *pending = [self->_completions copy];
            [self->_completions removeAllObjects];
            [self->_glLock unlock];
            for (dispatch_block_t done in pending) {
                done();
            }
            self->_keepAlive = nil;
            return;
        }
        // `EAGLContext.setCurrentContext:` failed: never call `render_free` with a nil context.
        // Re-arm foreground observers while holding `_keepAlive`.
        [self->_glLock unlock];
        atomic_store(&self->_attempting, false);
        [self scheduleWithImmediateCheck:NO];
    });
}

@end

@interface PolarMpvSurfaceView : UIView
- (instancetype)initWithContext:(EAGLContext *)ctx render:(mpv_render_context *)rctx;
- (void)frameReady;
- (void)tick;
- (void)setActive:(BOOL)active;
- (void)setPreferredVideoFPS:(double)fps;
- (void)invalidate;
- (void)invalidateAndThen:(nullable dispatch_block_t)onRenderFreed;
@end

@implementation PolarMpvDisplayTick
- (void)tick:(CADisplayLink *)link {
    (void)link;
    [self.view tick];
}
@end

@implementation PolarMpvSurfaceView {
    EAGLContext *_ctx;
    CAEAGLLayer *_glLayer;
    mpv_render_context *_rctx;
    dispatch_queue_t _queue;
    NSLock *_glLock;
    CADisplayLink *_link;
    GLuint _fbo;
    GLuint _color;
    GLint _w;
    GLint _h;
    BOOL _renderFreed;
    PolarMpvDeferredGLCleanup *_pendingDeferred;
    NSInteger _idleTicks;
    double _preferredVideoFPS;
    atomic_bool _frame;
    atomic_bool _redraw;
    atomic_bool _resize;
    atomic_bool _drawing;
    atomic_bool _active;
    atomic_bool _invalidated;
    atomic_bool _linkPaused;
    atomic_bool _wakeDispatched;
}

+ (Class)layerClass {
    return [CAEAGLLayer class];
}

- (instancetype)initWithContext:(EAGLContext *)ctx render:(mpv_render_context *)rctx {
    if ((self = [super initWithFrame:CGRectZero])) {
        _ctx = ctx;
        _rctx = rctx;
        _queue = dispatch_queue_create("polarity.mpv-draw", DISPATCH_QUEUE_SERIAL);
        _glLock = [NSLock new];
        BOOL initiallyActive = (UIApplication.sharedApplication.applicationState != UIApplicationStateBackground);
        _idleTicks = 0;
        _preferredVideoFPS = 0.0;
        atomic_store(&_resize, true);
        atomic_store(&_redraw, true);
        atomic_store(&_frame, false);
        atomic_store(&_drawing, false);
        atomic_store(&_active, initiallyActive);
        atomic_store(&_invalidated, false);
        atomic_store(&_linkPaused, !initiallyActive);
        atomic_store(&_wakeDispatched, false);

        self.userInteractionEnabled = NO;
        self.opaque = YES;
        self.backgroundColor = UIColor.blackColor;
        self.contentScaleFactor = UIScreen.mainScreen.nativeScale;

        CAEAGLLayer *layer = (CAEAGLLayer *)self.layer;
        _glLayer = layer;
        layer.opaque = YES;
        layer.drawableProperties = @{
            kEAGLDrawablePropertyRetainedBacking: @NO,
            kEAGLDrawablePropertyColorFormat: kEAGLColorFormatRGBA8,
        };

        PolarMpvDisplayTick *tick = [PolarMpvDisplayTick new];
        tick.view = self;
        _link = [CADisplayLink displayLinkWithTarget:tick selector:@selector(tick:)];
        [self updatePreferredFrameRateRangeOnMain];
        _link.paused = !initiallyActive;
        [_link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
    }
    return self;
}

- (void)updatePreferredFrameRateRangeOnMain {
    if (!_link) return;
    if (@available(iOS 15.0, tvOS 15.0, *)) {
        UIScreen *screen = self.window.screen ?: UIScreen.mainScreen;
        NSInteger maxFPS = screen ? screen.maximumFramesPerSecond : 60;
        float minimum = 24.0f;
        float maximum = 60.0f;
        float preferred = 60.0f;
        // On 120Hz ProMotion displays, tune cinema ~24fps streams to 48Hz (exact 2x cadence,
        // zero 3:2 judder, avoiding 120Hz spin); cap all video display-link ticks at <=60Hz.
        if (maxFPS >= 120 && _preferredVideoFPS >= 23.0 && _preferredVideoFPS <= 24.5) {
            preferred = 48.0f;
        } else if (_preferredVideoFPS > 25.5 && _preferredVideoFPS <= 31.0) {
            minimum = 30.0f;
            preferred = 60.0f;
        }
        _link.preferredFrameRateRange = CAFrameRateRangeMake(minimum, maximum, preferred);
    }
}

- (void)setPreferredVideoFPS:(double)fps {
    if (atomic_load(&_invalidated)) return;
    double clamped = (fps > 1.0 && fps <= 240.0) ? fps : 0.0;
    __weak PolarMpvSurfaceView *weakSelf = self;
    dispatch_block_t apply = ^{
        PolarMpvSurfaceView *strongSelf = weakSelf;
        if (!strongSelf || atomic_load(&strongSelf->_invalidated)) return;
        if (fabs(strongSelf->_preferredVideoFPS - clamped) < 0.25) return;
        strongSelf->_preferredVideoFPS = clamped;
        [strongSelf updatePreferredFrameRateRangeOnMain];
    };
    if (NSThread.isMainThread) {
        apply();
    } else {
        dispatch_async(dispatch_get_main_queue(), apply);
    }
}

- (void)pauseDisplayLinkOnMain {
    if (!_link) return;
    atomic_store(&_linkPaused, true);
    _link.paused = YES;
    // Dekker re-check: if a concurrent `frameReady` on mpv's thread observed `_linkPaused == false`
    // before we published `true`, unpause immediately so no video frame is ever stranded.
    if (self.window &&
        atomic_load(&_active) &&
        !atomic_load(&_invalidated) &&
        UIApplication.sharedApplication.applicationState != UIApplicationStateBackground &&
        self.bounds.size.width > 0 && self.bounds.size.height > 0 &&
        (atomic_load(&_frame) || atomic_load(&_redraw) || atomic_load(&_resize))) {
        _idleTicks = 0;
        atomic_store(&_linkPaused, false);
        _link.paused = NO;
    }
}

- (void)wakeDisplayLinkIfNeeded {
    if (!atomic_load(&_active) || atomic_load(&_invalidated)) return;
    if (!atomic_load(&_linkPaused)) return;
    if (atomic_exchange(&_wakeDispatched, true)) return;
    __weak PolarMpvSurfaceView *weakSelf = self;
    dispatch_block_t wake = ^{
        PolarMpvSurfaceView *strongSelf = weakSelf;
        if (!strongSelf) return;
        atomic_store(&strongSelf->_wakeDispatched, false);
        if (!strongSelf->_link || !strongSelf.window) return;
        if (!atomic_load(&strongSelf->_active) || atomic_load(&strongSelf->_invalidated)) return;
        if (UIApplication.sharedApplication.applicationState == UIApplicationStateBackground) return;
        if (strongSelf.bounds.size.width <= 0 || strongSelf.bounds.size.height <= 0) return;
        if (atomic_load(&strongSelf->_frame) || atomic_load(&strongSelf->_redraw) || atomic_load(&strongSelf->_resize)) {
            strongSelf->_idleTicks = 0;
            atomic_store(&strongSelf->_linkPaused, false);
            strongSelf->_link.paused = NO;
        }
    };
    if (NSThread.isMainThread) {
        wake();
    } else {
        dispatch_async(dispatch_get_main_queue(), wake);
    }
}

- (void)frameReady {
    atomic_store(&_frame, true);
    [self wakeDisplayLinkIfNeeded];
}

- (void)didMoveToWindow {
    [super didMoveToWindow];
    if (self.window) {
        CGFloat scale = self.window.screen.nativeScale;
        if (scale > 0 && fabs(self.contentScaleFactor - scale) > 0.01) {
            self.contentScaleFactor = scale;
        }
        [self updatePreferredFrameRateRangeOnMain];
        atomic_store(&_resize, true);
        atomic_store(&_redraw, true);
        [self wakeDisplayLinkIfNeeded];
    } else if (_link) {
        atomic_store(&_linkPaused, true);
        _link.paused = YES;
    }
}

- (void)layoutSubviews {
    [super layoutSubviews];
    if (self.bounds.size.width > 0 && self.bounds.size.height > 0) {
        atomic_store(&_resize, true);
        atomic_store(&_redraw, true);
        [self wakeDisplayLinkIfNeeded];
    }
}

- (void)setActive:(BOOL)active {
    if (atomic_load(&_invalidated)) return;
    BOOL wasActive = atomic_exchange(&_active, active);
    if (active) {
        atomic_store(&_redraw, true);
        void (^resumeLink)(void) = ^{
            if (!self->_link || !self.window || atomic_load(&self->_invalidated) || !atomic_load(&self->_active)) return;
            if (UIApplication.sharedApplication.applicationState == UIApplicationStateBackground) return;
            if (self.bounds.size.width <= 0 || self.bounds.size.height <= 0) return;
            self->_idleTicks = 0;
            atomic_store(&self->_linkPaused, false);
            self->_link.paused = NO;
        };
        if (NSThread.isMainThread) {
            resumeLink();
        } else {
            dispatch_async(dispatch_get_main_queue(), resumeLink);
        }
        return;
    }
    void (^pauseLink)(void) = ^{
        atomic_store(&self->_linkPaused, true);
        self->_link.paused = YES;
    };
    BOOL canUseGL = NO;
    if (NSThread.isMainThread) {
        pauseLink();
        canUseGL = (UIApplication.sharedApplication.applicationState != UIApplicationStateBackground);
    } else {
        dispatch_async(dispatch_get_main_queue(), pauseLink);
    }
    // Only flush queued GL commands on the active -> inactive transition while still foreground;
    // never execute OpenGL ES calls while `applicationState == UIApplicationStateBackground`.
    if (!wasActive) return;
    dispatch_sync(_queue, ^{
        [self->_glLock lock];
        if (canUseGL && !atomic_load(&self->_invalidated) && self->_rctx) {
            if ([EAGLContext setCurrentContext:self->_ctx]) {
                glFinish();
                [EAGLContext setCurrentContext:nil];
            }
        }
        [self->_glLock unlock];
    });
}

- (void)tick {
    if (!self.window || !atomic_load(&_active) || atomic_load(&_invalidated)) {
        if (_link) {
            atomic_store(&_linkPaused, true);
            _link.paused = YES;
        }
        return;
    }
    if (UIApplication.sharedApplication.applicationState == UIApplicationStateBackground) {
        if (_link) {
            atomic_store(&_linkPaused, true);
            _link.paused = YES;
        }
        return;
    }
    if (self.bounds.size.width <= 0 || self.bounds.size.height <= 0) {
        if (_link) {
            atomic_store(&_linkPaused, true);
            _link.paused = YES;
        }
        return;
    }
    if (!atomic_load(&_frame) && !atomic_load(&_redraw) && !atomic_load(&_resize)) {
        // Auto-pause CADisplayLink cleanly when idle (paused, buffering, or stopped) after
        // a brief grace period (~4 ticks) so 24–60fps playback never churns pause/resume while
        // idle states drop to 0Hz main-thread wakeups.
        if (!atomic_load(&_drawing)) {
            _idleTicks += 1;
            if (_idleTicks >= 4) {
                [self pauseDisplayLinkOnMain];
            }
        }
        return;
    }
    _idleTicks = 0;
    if (atomic_exchange(&_drawing, true)) return;
    // Allocate/resize CAEAGLLayer storage strictly on the main thread (iOS UIKit asserts
    // if `renderbufferStorage:fromDrawable:` mutates CALayer.contents on a background queue).
    // `_glLock` serializes `EAGLContext` and `_w`/`_h` access against any teardown.
    [_glLock lock];
    BOOL needsResize = atomic_exchange(&_resize, false) || _w <= 0 || _h <= 0;
    [_glLock unlock];
    if (needsResize) {
        [self makeBuffersOnMain];
    }
    [_glLock lock];
    BOOL hasValidSize = (_w > 0 && _h > 0);
    [_glLock unlock];
    if (!hasValidSize) {
        // Re-arm resize/redraw so transient drawable allocation failures recover on the next tick.
        atomic_store(&_resize, true);
        atomic_store(&_redraw, true);
        atomic_store(&_drawing, false);
        return;
    }
    dispatch_async(_queue, ^{
        [self drawFrame];
        atomic_store(&self->_drawing, false);
        if (atomic_load(&self->_frame) || atomic_load(&self->_redraw) || atomic_load(&self->_resize)) {
            [self wakeDisplayLinkIfNeeded];
        }
    });
}

- (void)makeBuffersOnMain {
    if (!self.window || self.bounds.size.width <= 0 || self.bounds.size.height <= 0 ||
        UIApplication.sharedApplication.applicationState == UIApplicationStateBackground) {
        [_glLock lock];
        _w = 0;
        _h = 0;
        [_glLock unlock];
        return;
    }
    [_glLock lock];
    if (atomic_load(&_invalidated) || !atomic_load(&_active) || !_rctx) {
        _w = 0;
        _h = 0;
        [_glLock unlock];
        return;
    }
    if (![EAGLContext setCurrentContext:_ctx]) {
        _w = 0;
        _h = 0;
        [_glLock unlock];
        return;
    }
    if (!_fbo) {
        glGenFramebuffers(1, &_fbo);
        glGenRenderbuffers(1, &_color);
    }
    glBindFramebuffer(GL_FRAMEBUFFER, _fbo);
    glBindRenderbuffer(GL_RENDERBUFFER, _color);
    if (![_ctx renderbufferStorage:GL_RENDERBUFFER fromDrawable:_glLayer]) {
        _w = 0;
        _h = 0;
        [EAGLContext setCurrentContext:nil];
        [_glLock unlock];
        return;
    }
    glFramebufferRenderbuffer(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_RENDERBUFFER, _color);
    glGetRenderbufferParameteriv(GL_RENDERBUFFER, GL_RENDERBUFFER_WIDTH, &_w);
    glGetRenderbufferParameteriv(GL_RENDERBUFFER, GL_RENDERBUFFER_HEIGHT, &_h);
    if (glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE) {
        _w = 0;
        _h = 0;
    }
    glFlush();
    [EAGLContext setCurrentContext:nil];
    [_glLock unlock];
}

- (void)drawFrame {
    [_glLock lock];
    if (!atomic_load(&_active) || atomic_load(&_invalidated) || !_rctx) {
        [_glLock unlock];
        return;
    }
    if (![EAGLContext setCurrentContext:_ctx]) {
        [_glLock unlock];
        return;
    }
    atomic_store(&_frame, false);
    atomic_store(&_redraw, false);
    if (_w > 0 && _h > 0) {
        g_mpv.render_update(_rctx);
        glBindFramebuffer(GL_FRAMEBUFFER, _fbo);
        mpv_opengl_fbo target = {.fbo = (int)_fbo, .w = _w, .h = _h, .internal_format = 0};
        int flip = 1;
        mpv_render_param params[] = {
            {MPV_RENDER_PARAM_OPENGL_FBO, &target},
            {MPV_RENDER_PARAM_FLIP_Y, &flip},
            {MPV_RENDER_PARAM_INVALID, NULL},
        };
        if (g_mpv.render_render(_rctx, params) < 0) {
            glClearColor(0, 0, 0, 1);
            glClear(GL_COLOR_BUFFER_BIT);
        }
        glBindRenderbuffer(GL_RENDERBUFFER, _color);
        [_ctx presentRenderbuffer:GL_RENDERBUFFER];
        g_mpv.render_report_swap(_rctx);
    }
    [EAGLContext setCurrentContext:nil];
    [_glLock unlock];
}

- (void)invalidate {
    [self invalidateAndThen:nil];
}

- (void)invalidateAndThen:(nullable dispatch_block_t)onRenderFreed {
    atomic_store(&_invalidated, true);
    atomic_store(&_active, false);
    atomic_store(&_linkPaused, true);
    if (!NSThread.isMainThread) {
        // Check `applicationState`, invalidate `CADisplayLink`, and keep UIView alive until main.
        dispatch_async(dispatch_get_main_queue(), ^{
            [self invalidateAndThen:onRenderFreed];
        });
        return;
    }
    CADisplayLink *link = _link;
    _link = nil;
    if (link) {
        [link invalidate];
    }
    BOOL canUseGL = (UIApplication.sharedApplication.applicationState != UIApplicationStateBackground);
    __block PolarMpvDeferredGLCleanup *newDeferred = nil;
    __block PolarMpvDeferredGLCleanup *existingDeferred = nil;
    __block BOOL runCompletionNow = NO;
    dispatch_sync(_queue, ^{
        [self->_glLock lock];
        if (self->_renderFreed) {
            runCompletionNow = YES;
            [self->_glLock unlock];
            return;
        }
        if (self->_pendingDeferred) {
            existingDeferred = self->_pendingDeferred;
            [self->_glLock unlock];
            return;
        }
        if (self->_rctx) {
            // Safe without a GL context per `render.h`: stops frame-ready callbacks immediately.
            g_mpv.render_set_update_callback(self->_rctx, NULL, NULL);
        }
        if (canUseGL && [EAGLContext setCurrentContext:self->_ctx]) {
            if (self->_rctx) {
                g_mpv.render_free(self->_rctx);
                self->_rctx = NULL;
            }
            if (self->_fbo) {
                glDeleteFramebuffers(1, &self->_fbo);
                glDeleteRenderbuffers(1, &self->_color);
                self->_fbo = 0;
                self->_color = 0;
            }
            glFinish();
            [EAGLContext setCurrentContext:nil];
            self->_renderFreed = YES;
            runCompletionNow = YES;
        } else if (self->_rctx || self->_fbo) {
            // App is backgrounded (or GL context unavailable): defer GL deletion &
            // `mpv_render_context_free` until foreground so iOS never triggers a background GPU
            // kill and `render_free` always runs with a valid `EAGLContext`.
            newDeferred = [[PolarMpvDeferredGLCleanup alloc] initWithContext:self->_ctx
                                                                      render:self->_rctx
                                                                         fbo:self->_fbo
                                                                       color:self->_color
                                                                       queue:self->_queue
                                                                      glLock:self->_glLock
                                                                  completion:onRenderFreed];
            self->_pendingDeferred = newDeferred;
            self->_rctx = NULL;
            self->_fbo = 0;
            self->_color = 0;
        } else {
            self->_renderFreed = YES;
            runCompletionNow = YES;
        }
        self->_w = 0;
        self->_h = 0;
        [self->_glLock unlock];
    });
    if (existingDeferred) {
        [existingDeferred addCompletion:onRenderFreed];
    } else if (newDeferred) {
        [newDeferred schedule];
    } else if (runCompletionNow && onRenderFreed) {
        onRenderFreed();
    }
}

@end

static void polar_mpv_render_update_cb(void *ctx) {
    [(__bridge PolarMpvSurfaceView *)ctx frameReady];
}

// --- PolarMpvEngine ---

@interface PolarMpvEngine (PolarInternal)
- (void)drainEvents;
@end

/// Heap-allocated, ARC-managed wakeup trampoline passed to `mpv_set_wakeup_callback`.
/// Retained until `mpv_terminate_destroy` finishes so mpv's background thread never
/// dereferences a deallocating `PolarMpvEngine`, and dispatches directly onto `_eventQueue`
/// without strongly retaining `PolarMpvEngine` on libmpv's wakeup thread (preventing `dealloc`
/// from ever running on libmpv's thread).
@interface PolarMpvWakeupContext : NSObject
- (instancetype)initWithEngine:(PolarMpvEngine *)engine eventQueue:(dispatch_queue_t)eventQueue;
- (void)markStopped;
- (void)wake;
@end

@implementation PolarMpvWakeupContext {
    __weak PolarMpvEngine *_engine;
    dispatch_queue_t _eventQueue;
    atomic_bool _stopped;
}

- (instancetype)initWithEngine:(PolarMpvEngine *)engine eventQueue:(dispatch_queue_t)eventQueue {
    if ((self = [super init])) {
        _engine = engine;
        _eventQueue = eventQueue;
        atomic_store(&_stopped, false);
    }
    return self;
}

- (void)markStopped {
    atomic_store(&_stopped, true);
}

- (void)wake {
    if (atomic_load(&_stopped)) return;
    __weak PolarMpvEngine *weakEngine = _engine;
    dispatch_async(_eventQueue, ^{
        PolarMpvEngine *engine = weakEngine;
        if (engine) {
            [engine drainEvents];
        }
    });
}

@end

static const uint64_t kPolarSubAddReplyTag = (1ULL << 62);

@implementation PolarMpvEngine {
    mpv_handle *_mpv;
    PolarMpvSurfaceView *_surface;
    dispatch_queue_t _eventQueue;
    dispatch_queue_t _statsQueue;
    NSLock *_propLock;
    NSMutableDictionary<NSNumber *, NSString *> *_pendingSubAddURLs;
    uint64_t _subAddSeq;
    PolarMpvWakeupContext *_wakeupCtx;
    void *_retainedWakeupCtx;
    atomic_bool _stopped;
    atomic_bool _vidDisabledForBackground;
    atomic_uint_fast64_t _loadGen;
    atomic_uint_fast64_t _activeLoadGen;
    uint64_t _pendingCommandGen;
    uint64_t _startedGen;
    int64_t _expectedEntryId;
    int64_t _activeEntryId;
    BOOL _loaded;
    BOOL _waitingForCache;
    uint64_t _throttledGen;
    CFTimeInterval _lastPosDispatchTime;
    double _lastDispatchedPos;
    BOOL _hasDispatchedPos;
    double _pendingPos;
    BOOL _hasPendingPos;
    CFTimeInterval _lastCacheDispatchTime;
    double _lastDispatchedCacheTime;
    BOOL _hasDispatchedCacheTime;
    BOOL _mpvPaused;
    BOOL _mpvSeeking;
    atomic_bool _forceImmediatePositionDispatch;
    NSString *_configuredHwdec;
    __weak id<PolarMpvEngineDelegate> _delegate;
}

+ (nullable NSString *)bundledLibmpvPathInBundle:(NSBundle *)bundle {
    NSURL *frameworks = bundle.privateFrameworksURL;
    if (!frameworks) return nil;
    NSURL *candidate = [frameworks URLByAppendingPathComponent:@"Libmpv.framework/Libmpv"];
    if ([NSFileManager.defaultManager fileExistsAtPath:candidate.path]) {
        return candidate.path;
    }
    return nil;
}

static void polar_mpv_wakeup_cb(void *ctx) {
    @autoreleasepool {
        PolarMpvWakeupContext *wakeup = (__bridge PolarMpvWakeupContext *)ctx;
        [wakeup wake];
    }
}

- (nullable instancetype)initWithLibmpvPath:(NSString *)path
                                    options:(NSDictionary<NSString *, NSString *> *)options
                                   delegate:(nullable id<PolarMpvEngineDelegate>)delegate
                                      error:(NSError **)error {
    if (!polar_load_libmpv(path, error)) {
        return nil;
    }
    if ((self = [super init])) {
        _delegate = delegate;
        _propLock = [NSLock new];
        _pendingSubAddURLs = [NSMutableDictionary new];
        _subAddSeq = 0;
        _configuredHwdec = [options[@"hwdec"] copy] ?: @"videotoolbox-copy";
        _eventQueue = dispatch_queue_create("polarity.mpv-events", DISPATCH_QUEUE_SERIAL);
        _statsQueue = dispatch_queue_create("polarity.mpv-stats", DISPATCH_QUEUE_SERIAL);
        atomic_store(&_stopped, false);
        atomic_store(&_vidDisabledForBackground, false);
        atomic_store(&_loadGen, 0);
        atomic_store(&_activeLoadGen, 0);
        _pendingCommandGen = 0;
        _startedGen = 0;
        _expectedEntryId = 0;
        _activeEntryId = 0;
        _throttledGen = 0;
        _lastPosDispatchTime = 0;
        _lastDispatchedPos = 0;
        _hasDispatchedPos = NO;
        _pendingPos = 0;
        _hasPendingPos = NO;
        _lastCacheDispatchTime = 0;
        _lastDispatchedCacheTime = 0;
        _hasDispatchedCacheTime = NO;
        _mpvPaused = NO;
        _mpvSeeking = NO;
        atomic_store(&_forceImmediatePositionDispatch, false);

        mpv_handle *h = g_mpv.create();
        if (!h) {
            if (error) *error = polar_mpv_error(@"mpv_create failed");
            return nil;
        }

        [options enumerateKeysAndObjectsUsingBlock:^(NSString *key, NSString *val, BOOL *stop) {
            (void)stop;
            g_mpv.set_option_string(h, key.UTF8String, val.UTF8String);
        }];

        int r = g_mpv.initialize(h);
        if (r < 0) {
            if (error) {
                *error = polar_mpv_error([NSString stringWithFormat:@"mpv_initialize: %s", g_mpv.error_string(r)]);
            }
            g_mpv.terminate_destroy(h);
            return nil;
        }

        EAGLContext *ctx = [[EAGLContext alloc] initWithAPI:kEAGLRenderingAPIOpenGLES3];
        if (!ctx) {
            if (error) *error = polar_mpv_error(@"Could not create OpenGL ES 3 context");
            g_mpv.terminate_destroy(h);
            return nil;
        }

        EAGLContext *prev = EAGLContext.currentContext;
        [EAGLContext setCurrentContext:ctx];
        mpv_opengl_init_params gl = {polar_gl_proc_address, NULL};
        mpv_render_param params[] = {
            {MPV_RENDER_PARAM_API_TYPE, (void *)"opengl"},
            {MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, &gl},
            {MPV_RENDER_PARAM_INVALID, NULL},
        };
        mpv_render_context *rctx = NULL;
        r = g_mpv.render_create(&rctx, h, params);
        [EAGLContext setCurrentContext:prev];
        if (r < 0 || !rctx) {
            if (error) {
                *error = polar_mpv_error([NSString stringWithFormat:@"mpv_render_context_create: %s", g_mpv.error_string(r)]);
            }
            g_mpv.terminate_destroy(h);
            return nil;
        }

        _mpv = h;
        _surface = [[PolarMpvSurfaceView alloc] initWithContext:ctx render:rctx];
        g_mpv.render_set_update_callback(rctx, polar_mpv_render_update_cb, (__bridge void *)_surface);

        g_mpv.observe_property(h, 0, "time-pos", MPV_FORMAT_DOUBLE);
        g_mpv.observe_property(h, 0, "duration", MPV_FORMAT_DOUBLE);
        g_mpv.observe_property(h, 0, "pause", MPV_FORMAT_FLAG);
        g_mpv.observe_property(h, 0, "paused-for-cache", MPV_FORMAT_FLAG);
        g_mpv.observe_property(h, 0, "track-list", MPV_FORMAT_STRING);
        g_mpv.observe_property(h, 0, "demuxer-cache-time", MPV_FORMAT_DOUBLE);
        g_mpv.observe_property(h, 0, "chapter-list", MPV_FORMAT_STRING);
        g_mpv.observe_property(h, 0, "seeking", MPV_FORMAT_FLAG);
        g_mpv.observe_property(h, 0, "container-fps", MPV_FORMAT_DOUBLE);
        g_mpv.observe_property(h, 0, "sub-delay", MPV_FORMAT_DOUBLE);

        _wakeupCtx = [[PolarMpvWakeupContext alloc] initWithEngine:self eventQueue:_eventQueue];
        _retainedWakeupCtx = (__bridge_retained void *)_wakeupCtx;
        g_mpv.set_wakeup_callback(h, polar_mpv_wakeup_cb, _retainedWakeupCtx);

        NSNotificationCenter *nc = NSNotificationCenter.defaultCenter;
        [nc addObserver:self selector:@selector(onWillResignActive) name:UIApplicationWillResignActiveNotification object:nil];
        [nc addObserver:self selector:@selector(onDidBecomeActive) name:UIApplicationDidBecomeActiveNotification object:nil];
        [nc addObserver:self selector:@selector(onDidEnterBackground) name:UIApplicationDidEnterBackgroundNotification object:nil];
    }
    return self;
}

- (UIView *)surfaceView {
    return _surface;
}

- (void)onWillResignActive {
    // Pause CADisplayLink, drain render queue, and call glFinish() while still foreground/active
    // so zero OpenGL ES work executes after iOS transitions the app to background.
    [_surface setActive:NO];
}

- (void)onDidEnterBackground {
    [self setBackgrounded:YES];
}

- (void)onDidBecomeActive {
    [self setBackgrounded:NO];
}

- (void)setBackgrounded:(BOOL)backgrounded {
    if (backgrounded) {
        [_surface setActive:NO];
        if (!_mpv || atomic_load(&_stopped)) return;
        atomic_store(&_vidDisabledForBackground, true);
        // Use async commands so foreground/background transitions never block the main thread on mpv's core lock.
        [self runCommand:@[@"set", @"vid", @"no"]];
    } else {
        [_surface setActive:YES];
        if (!_mpv || atomic_load(&_stopped)) return;
        if (atomic_exchange(&_vidDisabledForBackground, false)) {
            [_propLock lock];
            NSString *hw = _configuredHwdec.length > 0 ? [_configuredHwdec copy] : @"videotoolbox-copy";
            [_propLock unlock];
            [self runCommand:@[@"set", @"hwdec", hw]];
            [self runCommand:@[@"set", @"vid", @"auto"]];
        }
    }
}

- (void)setListProperty:(NSString *)name values:(NSArray<NSString *> *)values {
    if (!_mpv || atomic_load(&_stopped) || name.length == 0) return;
    NSUInteger count = values.count;
    char **cStrings = count > 0 ? calloc(count, sizeof(char *)) : NULL;
    mpv_node *nodes = count > 0 ? calloc(count, sizeof(mpv_node)) : NULL;
    for (NSUInteger i = 0; i < count; i++) {
        cStrings[i] = strdup(values[i].UTF8String);
        nodes[i].format = MPV_FORMAT_STRING;
        nodes[i].u.string = cStrings[i];
    }
    mpv_node_list list = {.num = (int)count, .values = nodes, .keys = NULL};
    mpv_node root;
    root.format = MPV_FORMAT_NODE_ARRAY;
    root.u.list = &list;
    if (g_mpv.set_property_async) {
        g_mpv.set_property_async(_mpv, 0, name.UTF8String, MPV_FORMAT_NODE, &root);
    } else {
        g_mpv.set_property(_mpv, name.UTF8String, MPV_FORMAT_NODE, &root);
    }

    for (NSUInteger i = 0; i < count; i++) {
        free(cStrings[i]);
    }
    free(cStrings);
    free(nodes);
}

- (void)runCommand:(NSArray<NSString *> *)args {
    [self runCommand:args replyUserdata:0];
}

- (void)runCommand:(NSArray<NSString *> *)args replyUserdata:(uint64_t)userdata {
    if (!_mpv || atomic_load(&_stopped) || args.count == 0) return;
    NSUInteger count = args.count;
    char **cStrings = calloc(count + 1, sizeof(char *));
    for (NSUInteger i = 0; i < count; i++) {
        cStrings[i] = strdup(args[i].UTF8String);
    }
    cStrings[count] = NULL;
    g_mpv.command_async(_mpv, userdata, (const char **)cStrings);
    for (NSUInteger i = 0; i < count; i++) {
        free(cStrings[i]);
    }
    free(cStrings);
}

- (void)loadURL:(NSString *)url headers:(NSArray<NSString *> *)headers startSeconds:(double)startSeconds {
    if (!_mpv || atomic_load(&_stopped)) return;
    uint64_t gen = atomic_fetch_add(&_loadGen, 1) + 1;
    atomic_store(&_activeLoadGen, gen);
    atomic_store(&_forceImmediatePositionDispatch, true);
    [_propLock lock];
    [_pendingSubAddURLs removeAllObjects];
    [_propLock unlock];
    [_surface setPreferredVideoFPS:0.0];
    _loaded = NO;
    _waitingForCache = NO;
    // Always set (or clear) stream headers asynchronously so auth/referer headers never leak across sources
    // and the main thread never blocks on mpv's core lock.
    [self setListProperty:@"http-header-fields" values:(headers ?: @[])];
    if (startSeconds > 0.5) {
        NSString *startVal = [NSString stringWithFormat:@"%.3f", startSeconds];
        [self setProperty:@"start" value:startVal];
    } else {
        [self setProperty:@"start" value:@"none"];
    }
    // Reset pause before `loadfile` so a prior pause (e.g. during source resolution) never opens the
    // next stream stuck paused while `PolarPlayerController` believes playback started unpaused.
    [self runCommand:@[@"set", @"pause", @"no"]];
    [self runCommand:@[@"loadfile", url, @"replace"] replyUserdata:gen];
}

- (void)stop {
    if (atomic_load(&_stopped) || !_mpv) return;
    atomic_fetch_add(&_loadGen, 1);
    atomic_store(&_activeLoadGen, 0);
    atomic_store(&_forceImmediatePositionDispatch, true);
    [_propLock lock];
    [_pendingSubAddURLs removeAllObjects];
    [_propLock unlock];
    [_surface setPreferredVideoFPS:0.0];
    _loaded = NO;
    _waitingForCache = NO;
    [self runCommand:@[@"stop"] replyUserdata:0];
}

- (void)setPaused:(BOOL)paused {
    atomic_store(&_forceImmediatePositionDispatch, true);
    [self runCommand:@[@"set", @"pause", paused ? @"yes" : @"no"]];
}

- (void)togglePause {
    atomic_store(&_forceImmediatePositionDispatch, true);
    [self runCommand:@[@"cycle", @"pause"]];
}

- (void)seekRelative:(double)seconds {
    atomic_store(&_forceImmediatePositionDispatch, true);
    NSString *delta = [NSString stringWithFormat:@"%.2f", seconds];
    [self runCommand:@[@"seek", delta, @"relative+exact"]];
}

- (void)seekAbsolute:(double)seconds {
    atomic_store(&_forceImmediatePositionDispatch, true);
    NSString *pos = [NSString stringWithFormat:@"%.2f", MAX(0.0, seconds)];
    [self runCommand:@[@"seek", pos, @"absolute+exact"]];
}

- (void)seekKeyframe:(double)seconds {
    atomic_store(&_forceImmediatePositionDispatch, true);
    NSString *pos = [NSString stringWithFormat:@"%.2f", MAX(0.0, seconds)];
    [self runCommand:@[@"seek", pos, @"absolute+keyframes"]];
}

- (void)setSpeed:(double)speed {
    NSString *val = [NSString stringWithFormat:@"%.2f", speed];
    [self setProperty:@"speed" value:val];
}

- (void)setVolume:(double)volume {
    NSString *val = [NSString stringWithFormat:@"%.0f", MIN(MAX(volume, 0.0), 150.0)];
    [self setProperty:@"volume" value:val];
}

- (void)setVideoZoom:(double)zoom {
    NSString *val = [NSString stringWithFormat:@"%.3f", zoom];
    [self setProperty:@"video-zoom" value:val];
}

- (void)selectAudioTrack:(NSInteger)trackID {
    NSString *val = trackID > 0 ? [NSString stringWithFormat:@"%ld", (long)trackID] : @"no";
    [self runCommand:@[@"set", @"aid", val]];
}

- (void)selectSubtitleTrack:(NSInteger)trackID {
    NSString *val = trackID > 0 ? [NSString stringWithFormat:@"%ld", (long)trackID] : @"no";
    [self runCommand:@[@"set", @"sid", val]];
}

- (void)addSubtitleURL:(NSString *)url {
    if (!_mpv || atomic_load(&_stopped) || url.length == 0) return;
    [_propLock lock];
    _subAddSeq += 1;
    uint64_t replyId = kPolarSubAddReplyTag | (_subAddSeq & ((1ULL << 62) - 1));
    _pendingSubAddURLs[@(replyId)] = [url copy];
    [_propLock unlock];
    [self runCommand:@[@"sub-add", url, @"select"] replyUserdata:replyId];
}

- (void)setProperty:(NSString *)name value:(NSString *)value {
    if (!_mpv || atomic_load(&_stopped) || name.length == 0 || !value) return;
    if ([name isEqualToString:@"hwdec"]) {
        [_propLock lock];
        _configuredHwdec = [value copy];
        [_propLock unlock];
    }
    if (g_mpv.set_property_async) {
        const char *utf8Val = value.UTF8String;
        g_mpv.set_property_async(_mpv, 0, name.UTF8String, MPV_FORMAT_STRING, (void *)&utf8Val);
    } else {
        [self runCommand:@[@"set", name, value]];
    }
}

- (nullable NSString *)stringProperty:(NSString *)name {
    if (!_mpv || atomic_load(&_stopped) || !g_mpv.get_property_string || !g_mpv.free_mem) return nil;
    char *raw = g_mpv.get_property_string(_mpv, name.UTF8String);
    if (!raw) return nil;
    NSString *result = [NSString stringWithUTF8String:raw];
    g_mpv.free_mem(raw);
    return result;
}

- (void)readStringProperties:(NSArray<NSString *> *)names
                  completion:(void (^)(NSDictionary<NSString *, NSString *> *values))completion {
    if (!completion) return;
    if (!_mpv || atomic_load(&_stopped) || !g_mpv.get_property_string || !g_mpv.free_mem || names.count == 0) {
        dispatch_async(dispatch_get_main_queue(), ^{
            completion(@{});
        });
        return;
    }
    NSArray<NSString *> *copiedNames = [names copy];
    __weak PolarMpvEngine *weakSelf = self;
    dispatch_async(_statsQueue, ^{
        PolarMpvEngine *strongSelf = weakSelf;
        if (!strongSelf || atomic_load(&strongSelf->_stopped) || !strongSelf->_mpv) {
            dispatch_async(dispatch_get_main_queue(), ^{
                completion(@{});
            });
            return;
        }
        mpv_handle *h = strongSelf->_mpv;
        NSMutableDictionary<NSString *, NSString *> *out = [NSMutableDictionary dictionaryWithCapacity:copiedNames.count];
        for (NSString *key in copiedNames) {
            if (atomic_load(&strongSelf->_stopped)) break;
            char *raw = g_mpv.get_property_string(h, key.UTF8String);
            if (!raw) continue;
            NSString *val = [NSString stringWithUTF8String:raw];
            g_mpv.free_mem(raw);
            if (val.length > 0) {
                out[key] = val;
            }
        }
        NSDictionary<NSString *, NSString *> *snapshot = [out copy];
        dispatch_async(dispatch_get_main_queue(), ^{
            completion(snapshot);
        });
    });
}

- (void)stepSubtitleLine:(NSInteger)delta {
    if (delta == 0) return;
    NSString *val = [NSString stringWithFormat:@"%ld", (long)delta];
    [self runCommand:@[@"sub-step", val]];
}

- (void)drainEvents {
    mpv_handle *h = _mpv;
    if (atomic_load(&_stopped) || !h) return;
    __weak PolarMpvEngine *weakSelf = self;
    while (!atomic_load(&_stopped)) {
        mpv_event *ev = g_mpv.wait_event(h, 0);
        if (!ev || ev->event_id == MPV_EVENT_NONE) break;

        uint64_t expectedGen = atomic_load(&_activeLoadGen);

        if (ev->event_id == MPV_EVENT_COMMAND_REPLY) {
            if ((ev->reply_userdata & kPolarSubAddReplyTag) != 0) {
                [_propLock lock];
                NSString *subURL = _pendingSubAddURLs[@(ev->reply_userdata)];
                [_pendingSubAddURLs removeObjectForKey:@(ev->reply_userdata)];
                [_propLock unlock];
                if (ev->error < 0 && subURL.length > 0) {
                    NSString *msg = [NSString stringWithFormat:@"%s", g_mpv.error_string(ev->error)];
                    uint64_t subGen = expectedGen;
                    dispatch_async(dispatch_get_main_queue(), ^{
                        PolarMpvEngine *strongSelf = weakSelf;
                        if (!strongSelf || atomic_load(&strongSelf->_stopped) ||
                            atomic_load(&strongSelf->_activeLoadGen) != subGen) return;
                        id<PolarMpvEngineDelegate> del = strongSelf->_delegate;
                        if ([del respondsToSelector:@selector(mpvEngine:didFailToAddSubtitleURL:message:)]) {
                            [del mpvEngine:strongSelf didFailToAddSubtitleURL:subURL message:msg];
                        }
                    });
                }
                continue;
            }
            if (ev->reply_userdata > 0 && ev->reply_userdata == expectedGen) {
                uint64_t cmdGen = ev->reply_userdata;
                if (ev->error < 0) {
                    _pendingCommandGen = 0;
                    _startedGen = 0;
                    _expectedEntryId = 0;
                    _activeEntryId = 0;
                    NSString *msg = [NSString stringWithFormat:@"Playback failed: %s", g_mpv.error_string(ev->error)];
                    dispatch_async(dispatch_get_main_queue(), ^{
                        PolarMpvEngine *strongSelf = weakSelf;
                        if (!strongSelf || atomic_load(&strongSelf->_stopped) ||
                            atomic_load(&strongSelf->_activeLoadGen) != cmdGen) return;
                        [strongSelf->_delegate mpvEngine:strongSelf didFailWithMessage:msg];
                    });
                } else {
                    _pendingCommandGen = cmdGen;
                    _startedGen = 0;
                    _activeEntryId = 0;
                    mpv_event_command *cmd = (mpv_event_command *)ev->data;
                    _expectedEntryId = cmd ? polar_extract_playlist_entry_id(&cmd->result) : 0;
                }
            }
            continue;
        }

        if (ev->event_id == MPV_EVENT_START_FILE) {
            int64_t entryId = ev->data ? ((mpv_event_start_file *)ev->data)->playlist_entry_id : 0;
            if (expectedGen != 0 && _pendingCommandGen == expectedGen &&
                (_expectedEntryId == 0 || entryId == _expectedEntryId)) {
                _startedGen = expectedGen;
                _activeEntryId = entryId;
                _expectedEntryId = 0;
            }
            continue;
        }

        if (expectedGen == 0 || _startedGen != expectedGen) {
            continue;
        }
        uint64_t eventGen = _startedGen;
        if (_throttledGen != eventGen) {
            _throttledGen = eventGen;
            _lastPosDispatchTime = 0;
            _lastDispatchedPos = 0;
            _hasDispatchedPos = NO;
            _pendingPos = 0;
            _hasPendingPos = NO;
            _lastCacheDispatchTime = 0;
            _lastDispatchedCacheTime = 0;
            _hasDispatchedCacheTime = NO;
            _mpvPaused = NO;
            _mpvSeeking = NO;
        }

        void (^flushPendingPosition)(void) = ^{
            if (!self->_hasPendingPos || self->_throttledGen != eventGen) return;
            double pendingPos = self->_pendingPos;
            self->_hasPendingPos = NO;
            self->_lastDispatchedPos = pendingPos;
            self->_hasDispatchedPos = YES;
            self->_lastPosDispatchTime = CACurrentMediaTime();
            dispatch_async(dispatch_get_main_queue(), ^{
                PolarMpvEngine *strongSelf = weakSelf;
                if (!strongSelf || atomic_load(&strongSelf->_stopped) ||
                    atomic_load(&strongSelf->_activeLoadGen) != eventGen) return;
                [strongSelf->_delegate mpvEngine:strongSelf didUpdatePosition:pendingPos];
            });
        };

        if (ev->event_id == MPV_EVENT_FILE_LOADED) {
            flushPendingPosition();
            BOOL isPausedOnLoad = NO;
            if (g_mpv.get_property_string && g_mpv.free_mem) {
                char *rawPause = g_mpv.get_property_string(h, "pause");
                if (rawPause) {
                    isPausedOnLoad = (strcmp(rawPause, "yes") == 0);
                    g_mpv.free_mem(rawPause);
                }
            }
            _mpvPaused = isPausedOnLoad;
            dispatch_async(dispatch_get_main_queue(), ^{
                PolarMpvEngine *strongSelf = weakSelf;
                if (!strongSelf || atomic_load(&strongSelf->_stopped) ||
                    atomic_load(&strongSelf->_activeLoadGen) != eventGen) return;
                strongSelf->_loaded = YES;
                [strongSelf->_delegate mpvEngineDidLoadFile:strongSelf];
                [strongSelf->_delegate mpvEngine:strongSelf didUpdatePaused:isPausedOnLoad];
                [strongSelf->_delegate mpvEngine:strongSelf didUpdateBuffering:strongSelf->_waitingForCache];
            });
        } else if (ev->event_id == MPV_EVENT_END_FILE && ev->data) {
            mpv_event_end_file *end = (mpv_event_end_file *)ev->data;
            if (_activeEntryId != 0 && end->playlist_entry_id != 0 &&
                end->playlist_entry_id != _activeEntryId) {
                continue;
            }
            int reason = end->reason;
            int errCode = end->error;
            if (reason == MPV_END_FILE_REASON_REDIRECT) {
                if (end->playlist_insert_num_entries > 0) {
                    _expectedEntryId = end->playlist_insert_id;
                    _pendingCommandGen = eventGen;
                    _activeEntryId = 0;
                    _startedGen = 0;
                }
                continue;
            }
            if (reason == MPV_END_FILE_REASON_EOF) {
                flushPendingPosition();
                dispatch_async(dispatch_get_main_queue(), ^{
                    PolarMpvEngine *strongSelf = weakSelf;
                    if (!strongSelf || atomic_load(&strongSelf->_stopped) ||
                        atomic_load(&strongSelf->_activeLoadGen) != eventGen) return;
                    [strongSelf->_delegate mpvEngineDidReachEOF:strongSelf];
                });
            } else if (reason == MPV_END_FILE_REASON_ERROR) {
                NSString *msg = [NSString stringWithFormat:@"Playback failed: %s", g_mpv.error_string(errCode)];
                dispatch_async(dispatch_get_main_queue(), ^{
                    PolarMpvEngine *strongSelf = weakSelf;
                    if (!strongSelf || atomic_load(&strongSelf->_stopped) ||
                        atomic_load(&strongSelf->_activeLoadGen) != eventGen) return;
                    [strongSelf->_delegate mpvEngine:strongSelf didFailWithMessage:msg];
                });
            }
        } else if (ev->event_id == MPV_EVENT_PROPERTY_CHANGE && ev->data) {
            mpv_event_property *prop = (mpv_event_property *)ev->data;
            if (!prop->name || !prop->data) continue;
            if (strcmp(prop->name, "time-pos") == 0 && prop->format == MPV_FORMAT_DOUBLE) {
                double pos = *(double *)prop->data;
                CFTimeInterval now = CACurrentMediaTime();
                BOOL forced = atomic_exchange(&_forceImmediatePositionDispatch, false);
                BOOL discontinuous = !_hasDispatchedPos
                    || forced
                    || _mpvPaused
                    || _mpvSeeking
                    || fabs(pos - _lastDispatchedPos) >= 1.0
                    || (pos < _lastDispatchedPos - 0.05);
                // Throttle steady playback time-pos callbacks to <=10Hz (>=100ms) while
                // delivering seeks, pauses, and discontinuities immediately.
                if (discontinuous || (now - _lastPosDispatchTime) >= 0.10) {
                    _lastPosDispatchTime = now;
                    _lastDispatchedPos = pos;
                    _hasDispatchedPos = YES;
                    _hasPendingPos = NO;
                    dispatch_async(dispatch_get_main_queue(), ^{
                        PolarMpvEngine *strongSelf = weakSelf;
                        if (!strongSelf || atomic_load(&strongSelf->_stopped) ||
                            atomic_load(&strongSelf->_activeLoadGen) != eventGen) return;
                        [strongSelf->_delegate mpvEngine:strongSelf didUpdatePosition:pos];
                    });
                } else {
                    _pendingPos = pos;
                    _hasPendingPos = YES;
                }
            } else if (strcmp(prop->name, "duration") == 0 && prop->format == MPV_FORMAT_DOUBLE) {
                double dur = *(double *)prop->data;
                dispatch_async(dispatch_get_main_queue(), ^{
                    PolarMpvEngine *strongSelf = weakSelf;
                    if (!strongSelf || atomic_load(&strongSelf->_stopped) ||
                        atomic_load(&strongSelf->_activeLoadGen) != eventGen) return;
                    [strongSelf->_delegate mpvEngine:strongSelf didUpdateDuration:dur];
                });
            } else if (strcmp(prop->name, "pause") == 0 && prop->format == MPV_FORMAT_FLAG) {
                BOOL paused = (*(int *)prop->data) != 0;
                _mpvPaused = paused;
                flushPendingPosition();
                atomic_store(&_forceImmediatePositionDispatch, true);
                dispatch_async(dispatch_get_main_queue(), ^{
                    PolarMpvEngine *strongSelf = weakSelf;
                    if (!strongSelf || atomic_load(&strongSelf->_stopped) ||
                        atomic_load(&strongSelf->_activeLoadGen) != eventGen) return;
                    [strongSelf->_delegate mpvEngine:strongSelf didUpdatePaused:paused];
                });
            } else if (strcmp(prop->name, "paused-for-cache") == 0 && prop->format == MPV_FORMAT_FLAG) {
                BOOL waiting = (*(int *)prop->data) != 0;
                dispatch_async(dispatch_get_main_queue(), ^{
                    PolarMpvEngine *strongSelf = weakSelf;
                    if (!strongSelf || atomic_load(&strongSelf->_stopped) ||
                        atomic_load(&strongSelf->_activeLoadGen) != eventGen) return;
                    strongSelf->_waitingForCache = waiting;
                    [strongSelf->_delegate mpvEngine:strongSelf didUpdateBuffering:(!strongSelf->_loaded || waiting)];
                });
            } else if (strcmp(prop->name, "demuxer-cache-time") == 0 && prop->format == MPV_FORMAT_DOUBLE) {
                double cacheTime = *(double *)prop->data;
                CFTimeInterval now = CACurrentMediaTime();
                BOOL shouldDeliverCache = !_hasDispatchedCacheTime
                    || fabs(cacheTime - _lastDispatchedCacheTime) >= 2.0
                    || (cacheTime < _lastDispatchedCacheTime - 0.5)
                    || ((now - _lastCacheDispatchTime) >= 0.25 && fabs(cacheTime - _lastDispatchedCacheTime) >= 0.25);
                if (shouldDeliverCache) {
                    _lastCacheDispatchTime = now;
                    _lastDispatchedCacheTime = cacheTime;
                    _hasDispatchedCacheTime = YES;
                    dispatch_async(dispatch_get_main_queue(), ^{
                        PolarMpvEngine *strongSelf = weakSelf;
                        if (!strongSelf || atomic_load(&strongSelf->_stopped) ||
                            atomic_load(&strongSelf->_activeLoadGen) != eventGen) return;
                        id<PolarMpvEngineDelegate> del = strongSelf->_delegate;
                        if ([del respondsToSelector:@selector(mpvEngine:didUpdateBufferedPosition:)]) {
                            [del mpvEngine:strongSelf didUpdateBufferedPosition:cacheTime];
                        }
                    });
                }
            } else if (strcmp(prop->name, "seeking") == 0 && prop->format == MPV_FORMAT_FLAG) {
                BOOL seeking = (*(int *)prop->data) != 0;
                _mpvSeeking = seeking;
                flushPendingPosition();
                atomic_store(&_forceImmediatePositionDispatch, true);
                dispatch_async(dispatch_get_main_queue(), ^{
                    PolarMpvEngine *strongSelf = weakSelf;
                    if (!strongSelf || atomic_load(&strongSelf->_stopped) ||
                        atomic_load(&strongSelf->_activeLoadGen) != eventGen) return;
                    id<PolarMpvEngineDelegate> del = strongSelf->_delegate;
                    if ([del respondsToSelector:@selector(mpvEngine:didUpdateSeeking:)]) {
                        [del mpvEngine:strongSelf didUpdateSeeking:seeking];
                    }
                });
            } else if (strcmp(prop->name, "container-fps") == 0 && prop->format == MPV_FORMAT_DOUBLE) {
                double fps = *(double *)prop->data;
                dispatch_async(dispatch_get_main_queue(), ^{
                    PolarMpvEngine *strongSelf = weakSelf;
                    if (!strongSelf || atomic_load(&strongSelf->_stopped) ||
                        atomic_load(&strongSelf->_activeLoadGen) != eventGen) return;
                    [strongSelf->_surface setPreferredVideoFPS:fps];
                });
            } else if (strcmp(prop->name, "sub-delay") == 0 && prop->format == MPV_FORMAT_DOUBLE) {
                double subDelay = *(double *)prop->data;
                if (isfinite(subDelay)) {
                    dispatch_async(dispatch_get_main_queue(), ^{
                        PolarMpvEngine *strongSelf = weakSelf;
                        if (!strongSelf || atomic_load(&strongSelf->_stopped) ||
                            atomic_load(&strongSelf->_activeLoadGen) != eventGen) return;
                        id<PolarMpvEngineDelegate> del = strongSelf->_delegate;
                        if ([del respondsToSelector:@selector(mpvEngine:didUpdateSubtitleDelay:)]) {
                            [del mpvEngine:strongSelf didUpdateSubtitleDelay:subDelay];
                        }
                    });
                }
            } else if (strcmp(prop->name, "track-list") == 0 && prop->format == MPV_FORMAT_STRING) {
                const char *raw = *(const char **)prop->data;
                if (raw) {
                    NSString *json = [NSString stringWithUTF8String:raw];
                    if (json) {
                        dispatch_async(dispatch_get_main_queue(), ^{
                            PolarMpvEngine *strongSelf = weakSelf;
                            if (!strongSelf || atomic_load(&strongSelf->_stopped) ||
                                atomic_load(&strongSelf->_activeLoadGen) != eventGen) return;
                            [strongSelf->_delegate mpvEngine:strongSelf didUpdateTrackListJSON:json];
                        });
                    }
                }
            } else if (strcmp(prop->name, "chapter-list") == 0 && prop->format == MPV_FORMAT_STRING) {
                const char *raw = *(const char **)prop->data;
                if (raw) {
                    NSString *json = [NSString stringWithUTF8String:raw];
                    if (json) {
                        dispatch_async(dispatch_get_main_queue(), ^{
                            PolarMpvEngine *strongSelf = weakSelf;
                            if (!strongSelf || atomic_load(&strongSelf->_stopped) ||
                                atomic_load(&strongSelf->_activeLoadGen) != eventGen) return;
                            id<PolarMpvEngineDelegate> del = strongSelf->_delegate;
                            if ([del respondsToSelector:@selector(mpvEngine:didUpdateChapterListJSON:)]) {
                                [del mpvEngine:strongSelf didUpdateChapterListJSON:json];
                            }
                        });
                    }
                }
            }
        }
    }
}

static void polar_mpv_teardown_resources(mpv_handle *h,
                                         PolarMpvSurfaceView *surface,
                                         dispatch_queue_t eq,
                                         dispatch_queue_t sq,
                                         void *retainedWakeupCtx) {
    if (h) {
        g_mpv.set_wakeup_callback(h, NULL, NULL);
        // Stop playback & audio asynchronously (pure CPU, no GL, never blocks main thread on
        // network I/O) so even if GL teardown is deferred while backgrounded, playback halts right away.
        const char *stopCmd[] = {"stop", NULL};
        const char *pauseCmd[] = {"set", "pause", "yes", NULL};
        const char *vidCmd[] = {"set", "vid", "no", NULL};
        const char *aidCmd[] = {"set", "aid", "no", NULL};
        g_mpv.command_async(h, 0, stopCmd);
        g_mpv.command_async(h, 0, pauseCmd);
        g_mpv.command_async(h, 0, vidCmd);
        g_mpv.command_async(h, 0, aidCmd);
    }

    dispatch_block_t destroyCore = ^{
        if (!h) {
            if (retainedWakeupCtx) {
                (void)CFBridgingRelease(retainedWakeupCtx);
            }
            return;
        }
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
            if (eq) {
                dispatch_sync(eq, ^{});
            }
            if (sq) {
                dispatch_sync(sq, ^{});
            }
            g_mpv.terminate_destroy(h);
            if (retainedWakeupCtx) {
                (void)CFBridgingRelease(retainedWakeupCtx);
            }
        });
    };

    if (surface) {
        [surface invalidateAndThen:destroyCore];
    } else {
        destroyCore();
    }
}

- (void)close {
    if (atomic_exchange(&_stopped, true)) return;
    atomic_store(&_activeLoadGen, 0);
    [_propLock lock];
    [_pendingSubAddURLs removeAllObjects];
    [_propLock unlock];
    [_wakeupCtx markStopped];
    [NSNotificationCenter.defaultCenter removeObserver:self];

    mpv_handle *h = _mpv;
    PolarMpvSurfaceView *surface = _surface;
    dispatch_queue_t eq = _eventQueue;
    dispatch_queue_t sq = _statsQueue;
    void *retainedWakeupCtx = _retainedWakeupCtx;
    _retainedWakeupCtx = NULL;

    polar_mpv_teardown_resources(h, surface, eq, sq, retainedWakeupCtx);
}

- (void)dealloc {
    [NSNotificationCenter.defaultCenter removeObserver:self];
    PolarMpvSurfaceView *surface = _surface;
    _surface = nil;
    if (atomic_exchange(&_stopped, true)) {
        if (surface && !NSThread.isMainThread) {
            // Ensure the last strong reference to the UIView never deallocates off-main.
            dispatch_async(dispatch_get_main_queue(), ^{
                (void)surface;
            });
        }
        return;
    }
    atomic_store(&_activeLoadGen, 0);
    [_wakeupCtx markStopped];

    // Never call libmpv APIs synchronously from `dealloc`: if the final reference was released on
    // a libmpv or event thread, calling mpv APIs inline would deadlock (`client.h:1748`).
    // Dispatch onto the main queue so `PolarMpvSurfaceView` (UIView) checks `applicationState`,
    // tears down GL/CADisplayLink, and releases its final reference strictly on the main thread;
    // `polar_mpv_teardown_resources` moves `mpv_terminate_destroy` onto a background utility queue.
    mpv_handle *h = _mpv;
    dispatch_queue_t eq = _eventQueue;
    dispatch_queue_t sq = _statsQueue;
    void *retainedWakeupCtx = _retainedWakeupCtx;
    _retainedWakeupCtx = NULL;

    dispatch_async(dispatch_get_main_queue(), ^{
        polar_mpv_teardown_resources(h, surface, eq, sq, retainedWakeupCtx);
    });
}

@end
