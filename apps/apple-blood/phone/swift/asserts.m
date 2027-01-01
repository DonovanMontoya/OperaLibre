// Blood sees no Apple headers: it is told every number and size by hand. Here Xcode's compiler holds them against the headers. A
// line that fails names a wrong number in phone/app: change it there and here. Nothing of this file ends up in the app.
@import UIKit; @import WebKit; @import AVFoundation; @import CoreMedia; @import MediaPlayer; @import CarPlay; @import UserNotifications; @import Security; @import Foundation;
#include <objc/runtime.h>
#define IS(name, n) _Static_assert((long long)(name) == (n), #name " is not " #n)
#define SIZE(type, n) _Static_assert(sizeof(type) == (n), #type " is not " #n " bytes")

// sound.blood
IS(AVAudioSessionInterruptionTypeBegan, 1); IS(AVAudioSessionInterruptionOptionShouldResume, 1); IS(AVAudioSessionInterruptionReasonRouteDisconnected, 4);
IS(AVAudioSessionRouteChangeReasonNewDeviceAvailable, 1); IS(AVAudioSessionRouteChangeReasonOldDeviceUnavailable, 2); IS(AVAudioSessionSetActiveOptionNotifyOthersOnDeactivation, 1);
IS(AVPlayerActionAtItemEndAdvance, 0); IS(AVPlayerActionAtItemEndPause, 1); IS(AVPlayerItemStatusReadyToPlay, 1); IS(AVPlayerItemStatusFailed, 2);
IS(AVPlayerTimeControlStatusPaused, 0); IS(AVPlayerTimeControlStatusWaitingToPlayAtSpecifiedRate, 1); IS(AVPlayerTimeControlStatusPlaying, 2);
IS(NSKeyValueObservingOptionNew, 1); IS(NSKeyValueObservingOptionInitial, 4);
IS(MPNowPlayingPlaybackStatePlaying, 1); IS(MPNowPlayingPlaybackStatePaused, 2); IS(MPNowPlayingInfoMediaTypeAudio, 1);
IS(MPRemoteCommandHandlerStatusSuccess, 0); IS(MPRemoteCommandHandlerStatusCommandFailed, 200);
IS(UIApplicationStateActive, 0); IS(UIApplicationStateInactive, 1); IS(UIApplicationStateBackground, 2); IS(OBJC_ASSOCIATION_RETAIN_NONATOMIC, 1);
// keep.blood and windows.blood
IS(errSecItemNotFound, -25300); IS(errSecSuccess, 0); IS(NSURLSessionTaskStateSuspended, 1); IS(NSURLSessionResponseCancel, 0); IS(NSURLSessionResponseAllow, 1);
IS(NSURLErrorCancelled, -999); IS(NSURLErrorTimedOut, -1001); IS(NSURLErrorCannotFindHost, -1003); IS(NSURLErrorCannotConnectToHost, -1004); IS(NSURLErrorNetworkConnectionLost, -1005); IS(NSURLErrorDNSLookupFailed, -1006); IS(NSURLErrorNotConnectedToInternet, -1009);
IS(NSURLErrorInternationalRoamingOff, -1018); IS(NSURLErrorDataNotAllowed, -1020); IS(NSURLErrorSecureConnectionFailed, -1200); IS(NSURLErrorCannotLoadFromNetwork, -2000);
IS(kCFStringEncodingUTF8, 0x08000100);
// screen.blood
IS(UIUserInterfaceIdiomPad, 1); IS(UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight, 18);
IS(UIViewAutoresizingFlexibleLeftMargin | UIViewAutoresizingFlexibleRightMargin | UIViewAutoresizingFlexibleTopMargin | UIViewAutoresizingFlexibleBottomMargin, 45);
IS(UITabBarControllerModeTabBar, 1); IS(UITabPlacementFixed, 5); IS(UIScrollViewContentInsetAdjustmentNever, 2);
IS(WKAudiovisualMediaTypeNone, 0); IS(WKContentModeMobile, 1); IS(WKUserScriptInjectionTimeAtDocumentStart, 0); IS(WKNavigationActionPolicyCancel, 0); IS(WKNavigationActionPolicyAllow, 1); IS(WKPermissionDecisionGrant, 1);
IS(UISceneActivationStateForegroundActive, 0); IS(UIAlertControllerStyleAlert, 1); IS(UIAlertActionStyleDefault, 0); IS(UIAlertActionStyleCancel, 1);
IS(UIUserInterfaceStyleUnspecified, 0); IS(UIUserInterfaceStyleLight, 1); IS(UIUserInterfaceStyleDark, 2);
IS(UIViewAnimationOptionBeginFromCurrentState, 1 << 2); IS(UIViewAnimationOptionCurveEaseIn, 1 << 16); IS(UIViewAnimationOptionCurveEaseOut, 2 << 16);
IS(UIGestureRecognizerStateFailed, 5); IS(UIRectCornerTopRight | UIRectCornerBottomRight, 10); IS(UIStatusBarStyleDefault, 0); IS(UIStatusBarStyleLightContent, 1); IS(UIStatusBarStyleDarkContent, 3);
// plugins.blood
IS(UIImpactFeedbackStyleLight, 0); IS(UIImpactFeedbackStyleMedium, 1); IS(UIImpactFeedbackStyleHeavy, 2);
IS(UNAuthorizationOptionBadge | UNAuthorizationOptionSound | UNAuthorizationOptionAlert, 7);
IS(UNNotificationPresentationOptionBadge | UNNotificationPresentationOptionSound | UNNotificationPresentationOptionList | UNNotificationPresentationOptionBanner, 27);
IS(UNAuthorizationStatusNotDetermined, 0); IS(UNAuthorizationStatusDenied, 1); IS(UNAuthorizationStatusAuthorized, 2); IS(UIModalPresentationFullScreen, 0);
IS(UIDeviceOrientationPortrait, 1); IS(UIDeviceOrientationPortraitUpsideDown, 2); IS(UIDeviceOrientationLandscapeLeft, 3); IS(UIDeviceOrientationLandscapeRight, 4);
IS(UIInterfaceOrientationMaskPortrait, 2); IS(UIInterfaceOrientationMaskPortraitUpsideDown, 4); IS(UIInterfaceOrientationMaskLandscapeRight, 8); IS(UIInterfaceOrientationMaskLandscapeLeft, 16);
IS(UIInterfaceOrientationMaskAllButUpsideDown, 26); IS(UIInterfaceOrientationMaskAll, 30);
// carplay.blood
IS(CPListItemAccessoryTypeNone, 0); IS(CPListItemAccessoryTypeCloud, 2); IS(CPListItemPlayingIndicatorLocationTrailing, 1); IS(CPAlertActionStyleCancel, 1);
IS(UIImageSymbolWeightLight, 3); IS(UIImageRenderingModeAlwaysOriginal, 1);
// What Blood hands over by value, laid out by hand in shared/kit and phone/app.
SIZE(CGRect, 32); SIZE(UIEdgeInsets, 32); SIZE(CGAffineTransform, 48); SIZE(CMTime, 24); SIZE(CGFloat, 8); SIZE(NSInteger, 8);
_Static_assert(offsetof(CMTime, timescale) == 8 && offsetof(CMTime, flags) == 12 && offsetof(CMTime, epoch) == 16, "CMTime is laid out in another way");
_Static_assert(offsetof(UIEdgeInsets, left) == 8 && offsetof(UIEdgeInsets, bottom) == 16 && offsetof(CGAffineTransform, tx) == 32, "a structure is laid out in another way");
