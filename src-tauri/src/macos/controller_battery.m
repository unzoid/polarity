// A game controller's charge on a Mac (controllers.rs). gilrs reads none on macOS, but the
// GameController framework does, for the controllers it knows (Xbox, PlayStation, Switch Pro and
// MFi ones). WebKit's Gamepad API already uses the framework, so it's loaded anyway.

#import <Foundation/Foundation.h>
#import <GameController/GameController.h>

/// The charge (0–100) of the controller named `name` (what IOKit calls the product), or of the only
/// controller reporting one; -1 if none does. `charging` is set to 1 while it charges. Any thread
/// but the main one: the framework is read there, waiting at most half a second.
int polar_macos_controller_battery(const char *name, int *charging) {
    NSString *wanted = name ? [NSString stringWithUTF8String:name] : nil;
    __block int level = -1;
    __block int charge = 0;
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_main_queue(), ^{
        if (@available(macOS 11.0, *)) {
            GCController *pick = nil;
            GCController *only = nil;
            int reporting = 0;
            for (GCController *pad in GCController.controllers) {
                GCDeviceBattery *battery = pad.battery;
                if (!battery || (battery.batteryState == GCDeviceBatteryStateUnknown && battery.batteryLevel <= 0)) continue;
                reporting++;
                only = pad;
                if (wanted && [pad.vendorName isEqualToString:wanted]) pick = pad;
            }
            if (!pick && reporting == 1) pick = only;
            if (pick) {
                level = (int)lround(pick.battery.batteryLevel * 100.0);
                charge = pick.battery.batteryState == GCDeviceBatteryStateCharging;
            }
        }
        dispatch_semaphore_signal(done);
    });
    if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 500 * NSEC_PER_MSEC)) != 0) return -1;
    if (charging) *charging = charge;
    return level;
}
