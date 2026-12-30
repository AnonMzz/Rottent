#import "Bridge.h"
#import <TVVLCKit/TVVLCKit.h>
#import <TVVLCKit/vlc/libvlc.h>
#import <TVVLCKit/vlc/libvlc_media.h>
#import <objc/runtime.h>

// VLCKit's LibVLCBridging category, bundled in TVVLCKit 3.7.3.
@interface VLCMedia (LibVLCBridging)
- (id)initWithLibVLCMediaDescriptor:(void *)md;
@end
@interface VLCLibrary (VLCLibVLCBridging)
+ (void *)sharedInstance;
@end

@interface RTCursor : NSObject
@property(nonatomic,strong) id<TVReader> source;
@property(nonatomic) uint64_t position;
@end
@implementation RTCursor
@end

static int openVideo(void *opaque, void **context, uint64_t *size) {
    @autoreleasepool {
        RTCursor *cursor = [RTCursor new];
        cursor.source = (__bridge id<TVReader>)opaque;
        *size = cursor.source.byteCount;
        *context = (__bridge_retained void *)cursor;
        return 0;
    }
}
static ssize_t readVideo(void *context, unsigned char *buf, size_t length) {
    @autoreleasepool {
        RTCursor *cursor = (__bridge RTCursor *)context;
        NSInteger received = [cursor.source readAt:cursor.position into:buf limit:length];
        if (received > 0) cursor.position += received;
        return received;
    }
}
static int seekVideo(void *context, uint64_t offset) {
    RTCursor *cursor = (__bridge RTCursor *)context;
    if (offset > cursor.source.byteCount) return -1;
    cursor.position = offset;
    return 0;
}
static void closeVideo(void *context) { CFRelease(context); }

VLCMedia *TVMedia(id<TVReader> reader) {
    libvlc_media_t *raw = libvlc_media_new_callbacks([VLCLibrary sharedInstance],
        openVideo, readVideo, seekVideo, closeVideo, (__bridge void *)reader);
    if (!raw) return nil;
    VLCMedia *media = [[VLCMedia alloc] initWithLibVLCMediaDescriptor:raw];
    objc_setAssociatedObject(media, @selector(byteCount), reader, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    libvlc_media_release(raw);
    return media;
}
