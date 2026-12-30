#import <Foundation/Foundation.h>
@class VLCMedia;
NS_ASSUME_NONNULL_BEGIN
// libVLC pulls on its own decoder thread. These offsets are plaintext bytes.
@protocol TVReader
- (uint64_t)byteCount;
- (NSInteger)readAt:(uint64_t)offset into:(uint8_t *)buffer limit:(NSUInteger)limit;
@end
VLCMedia * _Nullable TVMedia(id<TVReader> reader);
NS_ASSUME_NONNULL_END
