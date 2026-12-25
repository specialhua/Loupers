#import <AppKit/AppKit.h>
#import <DiskArbitration/DiskArbitration.h>
#import <ImageIO/ImageIO.h>
static NSURL *url(const char *s) {return [NSURL fileURLWithFileSystemRepresentation:s isDirectory:NO relativeToURL:nil];}
static CGImageSourceRef source(const char *p){
 return CGImageSourceCreateWithURL((__bridge CFURLRef)url(p),(__bridge CFDictionaryRef)@{(__bridge id)kCGImageSourceShouldCache:@NO});
}
unsigned char *im_image(const char *p,unsigned max,unsigned *w,unsigned *h){
 @autoreleasepool {
 CGImageSourceRef s=source(p);if(!s)return NULL;
 NSDictionary *opts=@{(__bridge id)kCGImageSourceCreateThumbnailFromImageAlways:@YES,(__bridge id)kCGImageSourceCreateThumbnailWithTransform:@YES,(__bridge id)kCGImageSourceThumbnailMaxPixelSize:@(max?max:32768)};
 CGImageRef img=CGImageSourceCreateThumbnailAtIndex(s,0,(__bridge CFDictionaryRef)opts);CFRelease(s);
 if(!img)return NULL;
 *w=(unsigned)CGImageGetWidth(img);*h=(unsigned)CGImageGetHeight(img);
 size_t count=(size_t)*w * *h;
 if(!count||count>125000000){CGImageRelease(img);return NULL;}
 unsigned char *out=calloc(count,4);
 CGColorSpaceRef rgb=CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
 CGContextRef ctx=out?CGBitmapContextCreate(out,*w,*h,8,*w*4,rgb,kCGImageAlphaPremultipliedLast|kCGBitmapByteOrder32Big):NULL;
 CGColorSpaceRelease(rgb);
 if(ctx){CGContextDrawImage(ctx,CGRectMake(0,0,*w,*h),img);CGContextRelease(ctx);}
 else{free(out);out=NULL;}
 CGImageRelease(img);return out;
 }}
char *im_read(const char *p,int *rating){
 @autoreleasepool{
 CGImageSourceRef src=source(p);if(!src)return NULL;
 CGImageMetadataRef md=CGImageSourceCopyMetadataAtIndex(src,0,NULL);CFRelease(src);
 if(!md)return strdup("");
 NSString *a=CFBridgingRelease(CGImageMetadataCopyStringValueWithPath(md,NULL,CFSTR("xmp:Rating")));
 NSString *b=CFBridgingRelease(CGImageMetadataCopyStringValueWithPath(md,NULL,CFSTR("xmp:Label")));
 *rating=a.intValue;CFRelease(md);return strdup(b.UTF8String?:"");
 }}
int im_write(const char *p,const char *tmp,int rating,const char *label,const char *date){
 @autoreleasepool{
 CGImageSourceRef src=source(p);if(!src)return 0;
 CFStringRef type=CGImageSourceGetType(src);
 if(!type||CGImageSourceGetCount(src)!=1){CFRelease(src);return 0;}
 CGMutableImageMetadataRef md=CGImageMetadataCreateMutable();
 CGImageMetadataRegisterNamespaceForPrefix(md,CFSTR("http://ns.adobe.com/xap/1.0/"),CFSTR("xmp"),NULL);
 NSDictionary *values=@{@"Rating":@(rating).stringValue,@"Label":@(label),@"MetadataDate":@(date)};
 BOOL ok=YES;
 for(NSString *k in values){
 CGImageMetadataTagRef tag=CGImageMetadataTagCreate(CFSTR("http://ns.adobe.com/xap/1.0/"),CFSTR("xmp"),(__bridge CFStringRef)k,kCGImageMetadataTypeString,(__bridge CFTypeRef)values[k]);
 if(!tag){ok=NO;break;}
 ok=CGImageMetadataSetTagWithPath(md,NULL,(__bridge CFStringRef)[@"xmp:" stringByAppendingString:k],tag);CFRelease(tag);if(!ok)break;
 }
 CGImageDestinationRef dst=CGImageDestinationCreateWithURL((__bridge CFURLRef)url(tmp),type,1,NULL);
 NSDictionary *opts=@{(__bridge id)kCGImageDestinationMetadata:(__bridge id)md,(__bridge id)kCGImageDestinationMergeMetadata:@YES};
 ok=ok&&dst&&CGImageDestinationCopyImageSource(dst,src,(__bridge CFDictionaryRef)opts,NULL);
 if(dst)CFRelease(dst);CFRelease(md);
 if(ok){
 CGImageSourceRef after=source(tmp);
 if(!after)ok=NO;
 else{
 NSDictionary *a=CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(src,0,NULL));
 NSDictionary *b=CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(after,0,NULL));
 for(id k in @[(__bridge id)kCGImagePropertyOrientation,(__bridge id)kCGImagePropertyProfileName,(__bridge id)kCGImagePropertyPixelWidth,(__bridge id)kCGImagePropertyPixelHeight]){
 if(a[k]&&![a[k] isEqual:b[k]])ok=NO;
 }
 if(@available(macOS 11.0,*)){
 NSMutableArray *types=[NSMutableArray arrayWithObject:(__bridge id)kCGImageAuxiliaryDataTypeHDRGainMap];
 if(@available(macOS 15.0,*)) [types addObject:(__bridge id)kCGImageAuxiliaryDataTypeISOGainMap];
 for (NSString *kind in types) {
 NSDictionary *g=CFBridgingRelease(CGImageSourceCopyAuxiliaryDataInfoAtIndex(src,0,(__bridge CFStringRef)kind));
 if(g){NSDictionary *h=CFBridgingRelease(CGImageSourceCopyAuxiliaryDataInfoAtIndex(after,0,(__bridge CFStringRef)kind));
 id key=(__bridge id)kCGImageAuxiliaryDataInfoData;if(![g[key] isEqual:h[key]])ok=NO;}
 }
 }
 CFRelease(after);
 }}
 CFRelease(src);return ok;
 }}
char *im_trash(const char *p){
 @autoreleasepool { NSURL *out=nil;
 if(![[NSFileManager defaultManager] trashItemAtURL:url(p) resultingItemURL:&out error:nil]||!out)return NULL;
 return strdup(out.fileSystemRepresentation);
 }}
int im_restore(const char *from,const char *to){
 @autoreleasepool{return [[NSFileManager defaultManager] moveItemAtURL:url(from) toURL:url(to) error:nil];}}
char *im_pick(void){@autoreleasepool{
 NSOpenPanel *panel=[NSOpenPanel openPanel];panel.canChooseFiles=NO;panel.canChooseDirectories=YES;
 if([panel runModal]!=NSModalResponseOK)return NULL;
 return strdup(panel.URL.fileSystemRepresentation);
 }}


int loupers_language(void) {
 @autoreleasepool {
 NSString *s = [NSLocale preferredLanguages].firstObject.lowercaseString;
 if (!s.length) return -1;
 return [s hasPrefix:@"zh"] && ![s containsString:@"hant"] && ![s containsString:@"-tw"] && ![s containsString:@"-hk"] && ![s containsString:@"-mo"];
 }
}

static int is_sd_disk(DADiskRef disk) {
 if (!disk) return -1;
 int sd = -1;
 CFDictionaryRef desc = DADiskCopyDescription(disk);
 if (desc) {
  CFTypeRef proto = CFDictionaryGetValue(desc, kDADiskDescriptionDeviceProtocolKey);
  if (proto && CFGetTypeID(proto) == CFStringGetTypeID()) {
   NSString *s = (__bridge NSString *)proto;
   sd = ([s caseInsensitiveCompare:@"Secure Digital"] == NSOrderedSame) ? 1 : 0;
  }
  CFRelease(desc);
 }
 return sd;
}

int im_volume(const char *p, int *local, int *internal, int *removable, int *secure_digital, char **name_out) {
 @autoreleasepool {
  *local = -1;
  *internal = -1;
  *removable = -1;
  *secure_digital = 0;
  *name_out = NULL;
  if (!p || !*p) return 0;
  NSURL *u = [NSURL fileURLWithFileSystemRepresentation:p isDirectory:YES relativeToURL:nil];
  if (!u) return 0;
  BOOL is_dir = NO;
  if (![[NSFileManager defaultManager] fileExistsAtPath:u.path isDirectory:&is_dir] || !is_dir) {
   return 0;
  }
  NSArray *keys = @[
   NSURLVolumeURLKey,
   NSURLVolumeNameKey,
   NSURLVolumeLocalizedNameKey,
   NSURLVolumeIsLocalKey,
   NSURLVolumeIsInternalKey,
   NSURLVolumeIsRemovableKey
  ];
  NSDictionary *vals = [u resourceValuesForKeys:keys error:nil];
  if (!vals) return 1;
  NSNumber *v_local = vals[NSURLVolumeIsLocalKey];
  NSNumber *v_internal = vals[NSURLVolumeIsInternalKey];
  NSNumber *v_removable = vals[NSURLVolumeIsRemovableKey];
  if ([v_local isKindOfClass:[NSNumber class]]) *local = v_local.boolValue ? 1 : 0;
  if ([v_internal isKindOfClass:[NSNumber class]]) *internal = v_internal.boolValue ? 1 : 0;
  if ([v_removable isKindOfClass:[NSNumber class]]) *removable = v_removable.boolValue ? 1 : 0;
  NSString *v_name = vals[NSURLVolumeNameKey];
  if (![v_name isKindOfClass:[NSString class]] || !v_name.length) {
   v_name = vals[NSURLVolumeLocalizedNameKey];
  }
  if ([v_name isKindOfClass:[NSString class]] && v_name.length) {
   *name_out = strdup(v_name.UTF8String ?: "");
  }
  NSURL *vol_url = vals[NSURLVolumeURLKey];
  if ([vol_url isKindOfClass:[NSURL class]]) {
   DASessionRef session = DASessionCreate(kCFAllocatorDefault);
   if (session) {
    DADiskRef disk = DADiskCreateFromVolumePath(kCFAllocatorDefault, session, (__bridge CFURLRef)vol_url);
    if (disk) {
     int sd = is_sd_disk(disk);
     if (sd < 0) {
      DADiskRef whole = DADiskCopyWholeDisk(disk);
      if (whole) {
       sd = is_sd_disk(whole);
       CFRelease(whole);
      }
     }
     if (sd == 1) *secure_digital = 1;
     CFRelease(disk);
    }
    CFRelease(session);
   }
  }
  return 1;
 }
}

#include <copyfile.h>
#include <sys/acl.h>
#include <sys/xattr.h>
#include <sys/stat.h>

// copyfile may silently omit protected attributes. Verify the staged file.
static bool same_acl(int a, int b) {
    errno = 0;
    acl_t left = acl_get_fd(a);
    int error = errno;
    errno = 0;
    acl_t right = acl_get_fd(b);
    bool equal = !left && !right && error == ENOENT && errno == ENOENT;
    if (left && right) {
        char *x = acl_to_text(left, NULL), *y = acl_to_text(right, NULL);
        equal = x && y && !strcmp(x, y);
        if (x) acl_free(x);
        if (y) acl_free(y);
    }
    if (left) acl_free(left);
    if (right) acl_free(right);
    return equal;
}

static bool same_attribute(int a, int b, const char *name) {
    ssize_t size = fgetxattr(a, name, NULL, 0, 0, 0);
    if (size < 0 || size > (16 << 20) || size != fgetxattr(b, name, NULL, 0, 0, 0)) return false;
    if (!size) return true;
    void *x = malloc(size), *y = malloc(size);
    bool equal = x && y && fgetxattr(a, name, x, size, 0, 0) == size &&
                 fgetxattr(b, name, y, size, 0, 0) == size && !memcmp(x, y, size);
    free(x);
    free(y);
    return equal;
}

bool im_attributes(int a, int b) {
    struct stat st;
    if (fstat(a, &st) || st.st_nlink != 1 || !S_ISREG(st.st_mode)) return false;
    if (fcopyfile(a, b, NULL, COPYFILE_ACL | COPYFILE_XATTR) || !same_acl(a,b)) return false;
    ssize_t size = flistxattr(a, NULL, 0, 0);
    if (size < 0 || size > (1 << 20) || size != flistxattr(b, NULL, 0, 0)) return false;
    if (!size) return true;
    char *names = malloc(size);
    bool ok = names && flistxattr(a, names, size, 0) == size;
    for (ssize_t i = 0; ok && i < size; i += strlen(names+i)+1)
        ok = same_attribute(a, b, names+i);
    free(names);
    return ok;
}

#include <mach/mach.h>
uint64_t im_footprint(void) {
    task_vm_info_data_t info = {0};
    mach_msg_type_number_t count = TASK_VM_INFO_COUNT;
    if (task_info(mach_task_self(), TASK_VM_INFO, (task_info_t)&info, &count) != KERN_SUCCESS) return 0;
    return info.phys_footprint;
}
