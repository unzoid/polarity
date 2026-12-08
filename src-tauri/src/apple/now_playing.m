// Now Playing on macOS and iOS (media_session/apple.rs): what plays in MPNowPlayingInfoCenter (macOS's
// Now Playing in Control Center and the menu bar; the iPhone's Lock Screen and Control Center), and the
// media keys, headset buttons and those controls through MPRemoteCommandCenter, sent back to Rust.

#import <Foundation/Foundation.h>
#import <MediaPlayer/MediaPlayer.h>
#include <stddef.h>
#include <stdint.h>
#if TARGET_OS_IPHONE
#import <UIKit/UIKit.h>
#else
#import <AppKit/AppKit.h>
#endif

// media_session/apple.rs. 0 play, 1 pause, 2 toggle, 3 next, 4 previous, 5 seek to `position`.
extern void polar_media_command(int action, double position);

static BOOL registered = NO;
// Monotonic artwork generation tracked on the main queue so late async fetches never apply stale artwork.
static uint64_t currentArtworkGen = 0;

static void handle(MPRemoteCommand *command, int action) {
    [command addTargetWithHandler:^MPRemoteCommandHandlerStatus(MPRemoteCommandEvent *event) {
        (void)event;
        polar_media_command(action, 0);
        return MPRemoteCommandHandlerStatusSuccess;
    }];
}

static void register_commands(void) {
    if (registered) return;
    registered = YES;
    MPRemoteCommandCenter *c = [MPRemoteCommandCenter sharedCommandCenter];
    handle(c.playCommand, 0);
    handle(c.pauseCommand, 1);
    handle(c.togglePlayPauseCommand, 2);
    handle(c.nextTrackCommand, 3);
    handle(c.previousTrackCommand, 4);
    [c.changePlaybackPositionCommand addTargetWithHandler:^MPRemoteCommandHandlerStatus(MPRemoteCommandEvent *event) {
        MPChangePlaybackPositionCommandEvent *seek = (MPChangePlaybackPositionCommandEvent *)event;
        polar_media_command(5, seek.positionTime);
        return MPRemoteCommandHandlerStatusSuccess;
    }];
}

static void apply_artwork(NSMutableDictionary *info, NSData *data) {
    if (!data || data.length == 0) return;
#if TARGET_OS_IPHONE
    UIImage *image = [UIImage imageWithData:data];
#else
    NSImage *image = [[NSImage alloc] initWithData:data];
#endif
    if (!image) return;
    CGSize bounds = image.size;
    if (bounds.width <= 0 || bounds.height <= 0) return;
    info[MPMediaItemPropertyArtwork] = [[MPMediaItemArtwork alloc] initWithBoundsSize:bounds
                                                                       requestHandler:^id(CGSize size) {
        (void)size;
        return image;
    }];
}

void polar_now_playing_set(const char *title, const char *subtitle, const uint8_t *artwork_bytes, size_t artwork_len,
                           uint64_t artwork_gen, int clear_artwork, int playing, double position, double duration,
                           double rate, int can_next, int can_previous) {
    @autoreleasepool {
        NSString *t = title ? ([NSString stringWithUTF8String:title] ?: @"") : @"";
        NSString *s = subtitle ? ([NSString stringWithUTF8String:subtitle] ?: @"") : @"";
        NSData *artData = (artwork_bytes && artwork_len > 0)
            ? [NSData dataWithBytes:artwork_bytes length:artwork_len]
            : nil;
        dispatch_async(dispatch_get_main_queue(), ^{
            register_commands();
            MPRemoteCommandCenter *c = [MPRemoteCommandCenter sharedCommandCenter];
            c.playCommand.enabled = YES;
            c.pauseCommand.enabled = YES;
            c.togglePlayPauseCommand.enabled = YES;
            c.nextTrackCommand.enabled = can_next != 0;
            c.previousTrackCommand.enabled = can_previous != 0;
            c.changePlaybackPositionCommand.enabled = duration > 0;
            MPNowPlayingInfoCenter *center = [MPNowPlayingInfoCenter defaultCenter];
            NSMutableDictionary *info = center.nowPlayingInfo
                ? [center.nowPlayingInfo mutableCopy]
                : [NSMutableDictionary dictionary];
            info[MPMediaItemPropertyTitle] = t;
            info[MPMediaItemPropertyArtist] = s;
            info[MPMediaItemPropertyPlaybackDuration] = @(duration);
            info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = @(position);
            // The system moves the time on from here at this rate, until the next update.
            info[MPNowPlayingInfoPropertyPlaybackRate] = @(playing ? rate : 0.0);
            info[MPNowPlayingInfoPropertyMediaType] = @(MPNowPlayingInfoMediaTypeVideo);
            if (artwork_gen >= currentArtworkGen) {
                currentArtworkGen = artwork_gen;
                if (clear_artwork != 0) {
                    [info removeObjectForKey:MPMediaItemPropertyArtwork];
                }
                if (artData) {
                    apply_artwork(info, artData);
                }
            }
            center.nowPlayingInfo = info;
#if !TARGET_OS_IPHONE
            center.playbackState = playing ? MPNowPlayingPlaybackStatePlaying : MPNowPlayingPlaybackStatePaused;
#endif
        });
    }
}

void polar_now_playing_set_artwork(uint64_t artwork_gen, const uint8_t *artwork_bytes, size_t artwork_len) {
    @autoreleasepool {
        if (!artwork_bytes || artwork_len == 0) return;
        NSData *artData = [NSData dataWithBytes:artwork_bytes length:artwork_len];
        if (!artData) return;
        dispatch_async(dispatch_get_main_queue(), ^{
            if (artwork_gen != currentArtworkGen) return;
            MPNowPlayingInfoCenter *center = [MPNowPlayingInfoCenter defaultCenter];
            if (!center.nowPlayingInfo) return;
            NSMutableDictionary *info = [center.nowPlayingInfo mutableCopy];
            apply_artwork(info, artData);
            center.nowPlayingInfo = info;
        });
    }
}

void polar_now_playing_clear(uint64_t artwork_gen) {
    @autoreleasepool {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (artwork_gen >= currentArtworkGen) {
                currentArtworkGen = artwork_gen;
            }
            MPNowPlayingInfoCenter *center = [MPNowPlayingInfoCenter defaultCenter];
            center.nowPlayingInfo = nil;
#if !TARGET_OS_IPHONE
            center.playbackState = MPNowPlayingPlaybackStateStopped;
#endif
            MPRemoteCommandCenter *c = [MPRemoteCommandCenter sharedCommandCenter];
            c.playCommand.enabled = NO;
            c.pauseCommand.enabled = NO;
            c.togglePlayPauseCommand.enabled = NO;
            c.nextTrackCommand.enabled = NO;
            c.previousTrackCommand.enabled = NO;
            c.changePlaybackPositionCommand.enabled = NO;
        });
    }
}
