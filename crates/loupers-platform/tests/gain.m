// Small synthetic HDR/SDR pair. Emit decoded auxiliary and ICC bytes for comparison.
#import <CoreImage/CoreImage.h>
#import <Foundation/Foundation.h>
#import <ImageIO/ImageIO.h>
int main(int argc,char **argv) {
    @autoreleasepool {
        if (@available(macOS 15.0, *)) {
            NSURL *file=[NSURL fileURLWithPath:@(argv[1])];
            CGColorSpaceRef space=CGColorSpaceCreateWithName(kCGColorSpaceDisplayP3);
            if(argc==3){
                CIImage *base=[[CIImage imageWithColor:[CIColor colorWithRed:0.7 green:0.55 blue:0.45]]
                    imageByCroppingToRect:CGRectMake(0,0,320,240)];
                base=[base imageBySettingProperties:@{(__bridge NSString *)kCGImagePropertyOrientation:@6}];
                CIImage *hdr=[base imageByApplyingFilter:@"CIExposureAdjust" withInputParameters:@{@"inputEV":@2}];
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
                if (@available(macOS 26.0,*)) hdr=[hdr imageBySettingContentHeadroom:4.0];
#endif
                NSError *error=nil;
                BOOL ok=[[CIContext context] writeHEIFRepresentationOfImage:base toURL:file
                    format:kCIFormatRGBA8 colorSpace:space options:@{kCIImageRepresentationHDRImage:hdr} error:&error];
                if(!ok){NSLog(@"%@",error);return 1;}
            }
            CGColorSpaceRelease(space);
            CGImageSourceRef src=CGImageSourceCreateWithURL((__bridge CFURLRef)file,NULL);
            if(!src)return 2;
            NSDictionary *aux=CFBridgingRelease(CGImageSourceCopyAuxiliaryDataInfoAtIndex(src,0,kCGImageAuxiliaryDataTypeHDRGainMap));
            if (!aux) aux=CFBridgingRelease(CGImageSourceCopyAuxiliaryDataInfoAtIndex(src,0,kCGImageAuxiliaryDataTypeISOGainMap));
            NSData *data=aux[(__bridge id)kCGImageAuxiliaryDataInfoData];
            if(!data.length)return 3;
            CGImageRef image=CGImageSourceCreateImageAtIndex(src,0,NULL);
            NSData *icc=CFBridgingRelease(CGColorSpaceCopyICCData(CGImageGetColorSpace(image)));
            if(!icc.length)return 4;
            NSDictionary *props=CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(src,0,NULL));
            printf("%d %lu %lu\n",[props[(__bridge id)kCGImagePropertyOrientation] intValue],icc.length,data.length);
            fwrite(icc.bytes,1,icc.length,stdout);
            fwrite(data.bytes,1,data.length,stdout);
            CGImageRelease(image);
            CFRelease(src);
            return 0;
        }
        return 77;
    }
}
