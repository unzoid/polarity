#import <Foundation/Foundation.h>
#import <UIKit/UIKit.h>

NS_ASSUME_NONNULL_BEGIN

@class PolarMpvEngine;

/// Main-thread callbacks delivered by `PolarMpvEngine` from mpv's event loop.
@protocol PolarMpvEngineDelegate <NSObject>
- (void)mpvEngine:(PolarMpvEngine *)engine didUpdatePosition:(double)position;
- (void)mpvEngine:(PolarMpvEngine *)engine didUpdateDuration:(double)duration;
- (void)mpvEngine:(PolarMpvEngine *)engine didUpdatePaused:(BOOL)paused;
- (void)mpvEngine:(PolarMpvEngine *)engine didUpdateBuffering:(BOOL)buffering;
- (void)mpvEngine:(PolarMpvEngine *)engine didUpdateTrackListJSON:(NSString *)json;
- (void)mpvEngineDidLoadFile:(PolarMpvEngine *)engine;
- (void)mpvEngineDidReachEOF:(PolarMpvEngine *)engine;
- (void)mpvEngine:(PolarMpvEngine *)engine didFailWithMessage:(NSString *)message;
@optional
- (void)mpvEngine:(PolarMpvEngine *)engine didUpdateBufferedPosition:(double)bufferedPosition;
- (void)mpvEngine:(PolarMpvEngine *)engine didUpdateChapterListJSON:(NSString *)json;
- (void)mpvEngine:(PolarMpvEngine *)engine didUpdateSeeking:(BOOL)seeking;
- (void)mpvEngine:(PolarMpvEngine *)engine didUpdateSubtitleDelay:(double)delaySeconds;
- (void)mpvEngine:(PolarMpvEngine *)engine didFailToAddSubtitleURL:(NSString *)url message:(NSString *)message;
@end

/// Standalone runtime-dlopen `libmpv` video player and OpenGL ES `UIView` surface.
/// Never links `Libmpv.framework` at build time so LGPL dynamic replacement and clean
/// `AVPlayer` fallback both work seamlessly.
@interface PolarMpvEngine : NSObject

/// The standalone `CAEAGLLayer`-backed view mpv renders into.
@property (nonatomic, readonly) UIView *surfaceView;

/// Returns the path to `Libmpv.framework/Libmpv` inside `bundle` when bundled, or `nil`.
+ (nullable NSString *)bundledLibmpvPathInBundle:(NSBundle *)bundle;

/// Initializes `libmpv` via `dlopen` at `path`, creates its OpenGL ES render context, and starts
/// the event pump. Must be called on the main thread.
- (nullable instancetype)initWithLibmpvPath:(NSString *)path
                                    options:(NSDictionary<NSString *, NSString *> *)options
                                   delegate:(nullable id<PolarMpvEngineDelegate>)delegate
                                      error:(NSError * _Nullable * _Nullable)error NS_DESIGNATED_INITIALIZER;

- (instancetype)init NS_UNAVAILABLE;

- (void)loadURL:(NSString *)url headers:(NSArray<NSString *> *)headers startSeconds:(double)startSeconds;
- (void)stop;
- (void)setPaused:(BOOL)paused;
- (void)togglePause;
- (void)seekRelative:(double)seconds;
- (void)seekAbsolute:(double)seconds;
- (void)seekKeyframe:(double)seconds;
- (void)setSpeed:(double)speed;
- (void)setVolume:(double)volume;
- (void)setVideoZoom:(double)zoom;
- (void)selectAudioTrack:(NSInteger)trackID;
- (void)selectSubtitleTrack:(NSInteger)trackID;
- (void)addSubtitleURL:(NSString *)url;
- (void)setProperty:(NSString *)name value:(NSString *)value;
- (nullable NSString *)stringProperty:(NSString *)name;

/// Reads multiple mpv string properties off the main thread and invokes `completion` on the main queue.
/// Never blocks the main thread on libmpv's core lock during network stalls.
- (void)readStringProperties:(NSArray<NSString *> *)names
                  completion:(void (^)(NSDictionary<NSString *, NSString *> *values))completion;

/// Steps subtitle timing to the adjacent subtitle event (`sub-step`, e.g. `-1` or `+1`).
- (void)stepSubtitleLine:(NSInteger)delta;

/// Explicitly suspends or resumes OpenGL ES rendering and video decoding across app backgrounding.
- (void)setBackgrounded:(BOOL)backgrounded;

/// Stops rendering, frees the render context with its GL context current, stops the event pump,
/// and destroys the mpv handle off the main thread. Safe to call more than once.
- (void)close;

@end

NS_ASSUME_NONNULL_END
