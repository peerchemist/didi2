#import <Cocoa/Cocoa.h>
#include <unistd.h>
@interface ProbeDelegate : NSObject <NSApplicationDelegate>
@property(strong) NSWindow *window;
@end
@implementation ProbeDelegate
- (void)applicationDidFinishLaunching:(NSNotification *)notification {
    NSString *mode = [NSProcessInfo.processInfo.environment objectForKey:@"DIDI_PROBE_MODE"];
    NSRect rect = NSMakeRect(100, 100, [mode isEqualToString:@"small"] ? 450 : 900, [mode isEqualToString:@"small"] ? 250 : 500);
    self.window = [[NSWindow alloc] initWithContentRect:rect styleMask:([mode hasPrefix:@"borderless"] ? NSWindowStyleMaskBorderless : (NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskMiniaturizable|NSWindowStyleMaskResizable)) backing:NSBackingStoreBuffered defer:NO];
    self.window.title = @"didi · native AppKit memory probe";
    self.window.releasedWhenClosed = NO;
    if ([mode isEqualToString:@"layered"]) self.window.contentView.wantsLayer = YES;
    [self.window makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
    [NSTimer scheduledTimerWithTimeInterval:30 repeats:NO block:^(NSTimer *timer) { [NSApp terminate:nil]; }];
}
@end
int main(void) {
    @autoreleasepool {
        NSString *mode = [NSProcessInfo.processInfo.environment objectForKey:@"DIDI_PROBE_MODE"];
        if ([mode isEqualToString:@"linked"]) { sleep(30); return 0; }
        NSApplication *app = [NSApplication sharedApplication];
        [app setActivationPolicy:([mode isEqualToString:@"accessory"] || [mode isEqualToString:@"borderless-accessory"]) ? NSApplicationActivationPolicyAccessory : NSApplicationActivationPolicyRegular];
        ProbeDelegate *delegate = [[ProbeDelegate alloc] init];
        app.delegate = delegate;
        [app run];
    }
    return 0;
}
