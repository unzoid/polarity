#import "PolarMpvEngine.h"

#import <OpenGLES/EAGL.h>
#import <OpenGLES/ES3/gl.h>
#import <QuartzCore/QuartzCore.h>
#include <dlfcn.h>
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
};

enum {
    MPV_EVENT_NONE = 0,
    MPV_EVENT_SHUTDOWN = 1,
    MPV_EVENT_END_FILE = 7,
    MPV_EVENT_FILE_LOADED = 8,
    MPV_EVENT_PROPERTY_CHANGE = 22,
};

enum {
    MPV_END_FILE_REASON_EOF = 0,
    MPV_END_FILE_REASON_ERROR = 4,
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

typedef struct mpv_event_end_file {
    int reason;
    int error;
    int64_t playlist_entry_id;
    int64_t playlist_insert_id;
    int playlist_insert_num_entries;
} mpv_event_end_file;

typedef struct {
    mpv_handle *(*create)(void);
    int (*set_option_string)(mpv_handle *, const char *, const char *);
    int (*set_option)(mpv_handle *, const char *, int, void *);
    int (*set_property)(mpv_handle *, const char *, int, void *);
    int (*set_property_string)(mpv_handle *, const char *, const char *);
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

static NSError *polar_mpv_error(NSString *message) {
    return [NSError errorWithDomain:@"app.getpolar.mpv"
                               code:1
                           userInfo:@{NSLocalizedDescriptionKey: message}];
}

static BOOL polar_load_libmpv(NSString *path, NSError **error) {
    if (g_libmpv != NULL) return YES;
    void *h = dlopen(path.fileSystemRepresentation, RTLD_NOW | RTLD_LOCAL);
    if (!h) {
        const char *e = dlerror();
        if (error) *error = polar_mpv_error([NSString stringWithFormat:@"dlopen failed: %s", e ? e : "unknown"]);
        return NO;
    }
#define LOAD_SYM(field, sym)                                                                                         \
    do {                                                                                                             \
        void *p = dlsym(h, sym);                                                                                     \
        if (!p) {                                                                                                    \
            dlclose(h);                                                                                              \
            if (error) *error = polar_mpv_error([NSString stringWithFormat:@"Libmpv lacks symbol %s", sym]);         \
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

    g_libmpv = h;
    return YES;
}

static void *polar_gl_proc_address(void *ctx, const char *name) {
    (void)ctx;
    static void *gl = NULL;
    if (!gl) {
        gl = dlopen("/System/Library/Frameworks/OpenGLES.framework/OpenGLES", RTLD_LAZY | RTLD_LOCAL);
    }
    return gl ? dlsym(gl, name) : NULL;
}

// --- Standalone OpenGL ES render surface view ---

@class PolarMpvSurfaceView;

@interface PolarMpvDisplayTick : NSObject
@property (nonatomic, weak) PolarMpvSurfaceView *view;
@end

@interface PolarMpvSurfaceView : UIView
- (instancetype)initWithContext:(EAGLContext *)ctx render:(mpv_render_context *)rctx;
- (void)frameReady;
- (void)tick;
- (void)setActive:(BOOL)active;
- (void)invalidate;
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
    CADisplayLink *_link;
    GLuint _fbo;
    GLuint _color;
    GLint _w;
    GLint _h;
    atomic_bool _frame;
    atomic_bool _redraw;
    atomic_bool _resize;
    atomic_bool _drawing;
    atomic_bool _active;
}

+ (Class)layerClass {
    return [CAEAGLLayer class];
}

- (instancetype)initWithContext:(EAGLContext *)ctx render:(mpv_render_context *)rctx {
    if ((self = [super initWithFrame:CGRectZero])) {
        _ctx = ctx;
        _rctx = rctx;
        _queue = dispatch_queue_create("polarity.mpv-draw", DISPATCH_QUEUE_SERIAL);
        atomic_store(&_resize, true);
        atomic_store(&_redraw, true);
        atomic_store(&_frame, false);
        atomic_store(&_drawing, false);
        atomic_store(&_active, UIApplication.sharedApplication.applicationState != UIApplicationStateBackground);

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
        [_link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
    }
    return self;
}

- (void)frameReady {
    atomic_store(&_frame, true);
}

- (void)layoutSubviews {
    [super layoutSubviews];
    atomic_store(&_resize, true);
    atomic_store(&_redraw, true);
}

- (void)setActive:(BOOL)active {
    atomic_store(&_active, active);
    if (active) {
        atomic_store(&_redraw, true);
        return;
    }
    dispatch_sync(_queue, ^{
        [EAGLContext setCurrentContext:self->_ctx];
        glFinish();
        [EAGLContext setCurrentContext:nil];
    });
}

- (void)tick {
    if (!self.window || !atomic_load(&_active)) return;
    if (!atomic_load(&_frame) && !atomic_load(&_redraw)) return;
    if (atomic_exchange(&_drawing, true)) return;
    dispatch_async(_queue, ^{
        [self drawFrame];
        atomic_store(&self->_drawing, false);
    });
}

- (void)makeBuffers {
    if (!_fbo) {
        glGenFramebuffers(1, &_fbo);
        glGenRenderbuffers(1, &_color);
    }
    glBindFramebuffer(GL_FRAMEBUFFER, _fbo);
    glBindRenderbuffer(GL_RENDERBUFFER, _color);
    [_ctx renderbufferStorage:GL_RENDERBUFFER fromDrawable:_glLayer];
    glFramebufferRenderbuffer(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_RENDERBUFFER, _color);
    glGetRenderbufferParameteriv(GL_RENDERBUFFER, GL_RENDERBUFFER_WIDTH, &_w);
    glGetRenderbufferParameteriv(GL_RENDERBUFFER, GL_RENDERBUFFER_HEIGHT, &_h);
    if (glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE) {
        _w = 0;
        _h = 0;
    }
}

- (void)drawFrame {
    if (!atomic_load(&_active) || !_rctx) return;
    [EAGLContext setCurrentContext:_ctx];
    if (atomic_exchange(&_resize, false)) {
        [self makeBuffers];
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
}

- (void)invalidate {
    atomic_store(&_active, false);
    [_link invalidate];
    _link = nil;
    dispatch_sync(_queue, ^{
        [EAGLContext setCurrentContext:self->_ctx];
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
    });
}

@end

static void polar_mpv_render_update_cb(void *ctx) {
    [(__bridge PolarMpvSurfaceView *)ctx frameReady];
}

// --- PolarMpvEngine ---

@implementation PolarMpvEngine {
    mpv_handle *_mpv;
    PolarMpvSurfaceView *_surface;
    dispatch_queue_t _eventQueue;
    atomic_bool _stopped;
    BOOL _loaded;
    BOOL _waitingForCache;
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
    PolarMpvEngine *engine = (__bridge PolarMpvEngine *)ctx;
    [engine wakeEvents];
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
        _eventQueue = dispatch_queue_create("polarity.mpv-events", DISPATCH_QUEUE_SERIAL);
        atomic_store(&_stopped, false);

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

        g_mpv.set_wakeup_callback(h, polar_mpv_wakeup_cb, (__bridge void *)self);

        NSNotificationCenter *nc = NSNotificationCenter.defaultCenter;
        [nc addObserver:self selector:@selector(onDidEnterBackground) name:UIApplicationDidEnterBackgroundNotification object:nil];
        [nc addObserver:self selector:@selector(onWillEnterForeground) name:UIApplicationWillEnterForegroundNotification object:nil];
    }
    return self;
}

- (UIView *)surfaceView {
    return _surface;
}

- (void)onDidEnterBackground {
    [self setBackgrounded:YES];
}

- (void)onWillEnterForeground {
    [self setBackgrounded:NO];
}

- (void)setBackgrounded:(BOOL)backgrounded {
    [_surface setActive:!backgrounded];
    if (!_mpv || atomic_load(&_stopped)) return;
    if (backgrounded) {
        g_mpv.set_property_string(_mpv, "vid", "no");
    } else {
        g_mpv.set_property_string(_mpv, "hwdec", "videotoolbox-copy");
        g_mpv.set_property_string(_mpv, "vid", "auto");
    }
}

- (void)setListProperty:(NSString *)name values:(NSArray<NSString *> *)values {
    if (!_mpv || atomic_load(&_stopped)) return;
    NSUInteger count = values.count;
    if (count == 0) return;

    char **cStrings = calloc(count, sizeof(char *));
    mpv_node *nodes = calloc(count, sizeof(mpv_node));
    for (NSUInteger i = 0; i < count; i++) {
        cStrings[i] = strdup(values[i].UTF8String);
        nodes[i].format = MPV_FORMAT_STRING;
        nodes[i].u.string = cStrings[i];
    }
    mpv_node_list list = {.num = (int)count, .values = nodes, .keys = NULL};
    mpv_node root;
    root.format = MPV_FORMAT_NODE_ARRAY;
    root.u.list = &list;
    g_mpv.set_property(_mpv, name.UTF8String, MPV_FORMAT_NODE, &root);

    for (NSUInteger i = 0; i < count; i++) {
        free(cStrings[i]);
    }
    free(cStrings);
    free(nodes);
}

- (void)runCommand:(NSArray<NSString *> *)args {
    if (!_mpv || atomic_load(&_stopped) || args.count == 0) return;
    NSUInteger count = args.count;
    char **cStrings = calloc(count + 1, sizeof(char *));
    for (NSUInteger i = 0; i < count; i++) {
        cStrings[i] = strdup(args[i].UTF8String);
    }
    cStrings[count] = NULL;
    g_mpv.command_async(_mpv, 0, (const char **)cStrings);
    for (NSUInteger i = 0; i < count; i++) {
        free(cStrings[i]);
    }
    free(cStrings);
}

- (void)loadURL:(NSString *)url headers:(NSArray<NSString *> *)headers startSeconds:(double)startSeconds {
    if (!_mpv || atomic_load(&_stopped)) return;
    _loaded = NO;
    _waitingForCache = NO;
    if (headers.count > 0) {
        [self setListProperty:@"http-header-fields" values:headers];
    }
    if (startSeconds > 0.5) {
        NSString *startVal = [NSString stringWithFormat:@"%.3f", startSeconds];
        g_mpv.set_property_string(_mpv, "start", startVal.UTF8String);
    } else {
        g_mpv.set_property_string(_mpv, "start", "none");
    }
    [self runCommand:@[@"loadfile", url, @"replace"]];
}

- (void)setPaused:(BOOL)paused {
    [self runCommand:@[@"set", @"pause", paused ? @"yes" : @"no"]];
}

- (void)togglePause {
    [self runCommand:@[@"cycle", @"pause"]];
}

- (void)seekRelative:(double)seconds {
    NSString *delta = [NSString stringWithFormat:@"%.2f", seconds];
    [self runCommand:@[@"seek", delta, @"relative+exact"]];
}

- (void)seekAbsolute:(double)seconds {
    NSString *pos = [NSString stringWithFormat:@"%.2f", MAX(0.0, seconds)];
    [self runCommand:@[@"seek", pos, @"absolute+exact"]];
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
    [self runCommand:@[@"sub-add", url, @"select"]];
}

- (void)setProperty:(NSString *)name value:(NSString *)value {
    if (!_mpv || atomic_load(&_stopped)) return;
    g_mpv.set_property_string(_mpv, name.UTF8String, value.UTF8String);
}

- (void)wakeEvents {
    if (atomic_load(&_stopped)) return;
    __weak PolarMpvEngine *weakSelf = self;
    dispatch_async(_eventQueue, ^{
        [weakSelf drainEvents];
    });
}

- (void)drainEvents {
    if (atomic_load(&_stopped) || !_mpv) return;
    while (!atomic_load(&_stopped)) {
        mpv_event *ev = g_mpv.wait_event(_mpv, 0);
        if (!ev || ev->event_id == MPV_EVENT_NONE) break;

        if (ev->event_id == MPV_EVENT_FILE_LOADED) {
            dispatch_async(dispatch_get_main_queue(), ^{
                self->_loaded = YES;
                [self->_delegate mpvEngineDidLoadFile:self];
                [self->_delegate mpvEngine:self didUpdateBuffering:self->_waitingForCache];
            });
        } else if (ev->event_id == MPV_EVENT_END_FILE && ev->data) {
            mpv_event_end_file *end = (mpv_event_end_file *)ev->data;
            int reason = end->reason;
            int errCode = end->error;
            if (reason == MPV_END_FILE_REASON_EOF) {
                dispatch_async(dispatch_get_main_queue(), ^{
                    [self->_delegate mpvEngineDidReachEOF:self];
                });
            } else if (reason == MPV_END_FILE_REASON_ERROR) {
                NSString *msg = [NSString stringWithFormat:@"Playback failed: %s", g_mpv.error_string(errCode)];
                dispatch_async(dispatch_get_main_queue(), ^{
                    [self->_delegate mpvEngine:self didFailWithMessage:msg];
                });
            }
        } else if (ev->event_id == MPV_EVENT_PROPERTY_CHANGE && ev->data) {
            mpv_event_property *prop = (mpv_event_property *)ev->data;
            if (!prop->name || !prop->data) continue;
            if (strcmp(prop->name, "time-pos") == 0 && prop->format == MPV_FORMAT_DOUBLE) {
                double pos = *(double *)prop->data;
                dispatch_async(dispatch_get_main_queue(), ^{
                    [self->_delegate mpvEngine:self didUpdatePosition:pos];
                });
            } else if (strcmp(prop->name, "duration") == 0 && prop->format == MPV_FORMAT_DOUBLE) {
                double dur = *(double *)prop->data;
                dispatch_async(dispatch_get_main_queue(), ^{
                    [self->_delegate mpvEngine:self didUpdateDuration:dur];
                });
            } else if (strcmp(prop->name, "pause") == 0 && prop->format == MPV_FORMAT_FLAG) {
                BOOL paused = (*(int *)prop->data) != 0;
                dispatch_async(dispatch_get_main_queue(), ^{
                    [self->_delegate mpvEngine:self didUpdatePaused:paused];
                });
            } else if (strcmp(prop->name, "paused-for-cache") == 0 && prop->format == MPV_FORMAT_FLAG) {
                BOOL waiting = (*(int *)prop->data) != 0;
                dispatch_async(dispatch_get_main_queue(), ^{
                    self->_waitingForCache = waiting;
                    [self->_delegate mpvEngine:self didUpdateBuffering:(!self->_loaded || waiting)];
                });
            } else if (strcmp(prop->name, "track-list") == 0 && prop->format == MPV_FORMAT_STRING) {
                const char *raw = *(const char **)prop->data;
                if (raw) {
                    NSString *json = [NSString stringWithUTF8String:raw];
                    if (json) {
                        dispatch_async(dispatch_get_main_queue(), ^{
                            [self->_delegate mpvEngine:self didUpdateTrackListJSON:json];
                        });
                    }
                }
            }
        }
    }
}

- (void)close {
    if (atomic_exchange(&_stopped, true)) return;
    [NSNotificationCenter.defaultCenter removeObserver:self];
    [_surface invalidate];

    mpv_handle *h = _mpv;
    _mpv = NULL;
    if (!h) return;

    g_mpv.set_wakeup_callback(h, NULL, NULL);
    dispatch_queue_t eq = _eventQueue;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
        dispatch_sync(eq, ^{});
        g_mpv.terminate_destroy(h);
    });
}

- (void)dealloc {
    if (!atomic_load(&_stopped)) {
        [self close];
    }
}

@end
