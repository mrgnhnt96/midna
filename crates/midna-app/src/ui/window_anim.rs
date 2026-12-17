//! A main window opening scales in, and one closing after a move or a closed terminal (it was
//! left empty) fades out: design A on the "Move terminals between windows" canvas
//! (`.win.opening`: 200ms from opacity 0 and scale .96 on cubic-bezier(.2,.8,.2,1);
//! `.win.closing`: to opacity 0 and scale .96 over 180ms, gone at 200ms).
//!
//! The NSWindow's alpha carries the fade (its shadow fades with it) and Core Animation scales
//! the window's content about its centre, so GPUI draws nothing extra. The launch's first
//! window has its own opening (`ui::twilight`). Reduce motion: no animation.
use crate::ui::twilight::{CGRect, ns_view_ptr, ns_window, reduce_motion};
use gpui_kit::*;
use objc2::runtime::{AnyClass, AnyObject, Bool, MessageReceiver};
use objc2::{Encode, Encoding, class, msg_send, sel};
use std::time::Duration;

/// The opening.
const OPEN_S: f64 = 0.2;
/// The closing fade, and when the window goes.
const CLOSE_S: f64 = 0.18;
pub const CLOSE_AFTER: Duration = Duration::from_millis(200);
/// How small the window starts (and ends, closing).
const SCALE: f64 = 0.96;

/// Core Animation's `CATransform3D`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Transform([f64; 16]);

const F: Encoding = f64::ENCODING;
unsafe impl Encode for Transform {
    const ENCODING: Encoding = Encoding::Struct("CATransform3D", &[F, F, F, F, F, F, F, F, F, F, F, F, F, F, F, F]);
}

/// Scale by `s` about (`cx`, `cy`) (a backing layer's anchor is its corner).
fn scale_about(s: f64, cx: f64, cy: f64) -> Transform {
    let mut m = [0.; 16];
    (m[0], m[5], m[10], m[15]) = (s, s, 1., 1.);
    (m[12], m[13]) = (cx * (1. - s), cy * (1. - s));
    Transform(m)
}

/// Whether windows animate now (not with Reduce motion, nor in an offscreen snapshot).
fn animates() -> bool {
    !reduce_motion() && std::env::var("MIDNA_SNAPSHOT").is_err()
}

/// A new main window (not the launch's first): hidden until its first frame, then it scales in.
pub fn open(window: &mut Window) {
    if !animates() {
        return;
    }
    let Some(ns) = ns_window(window) else { return };
    ns.setAlphaValue(0.);
    window.on_next_frame(|window, _| {
        let Some(ns) = ns_window(window) else { return };
        let Some(view) = ns_view_ptr(window) else { return };
        scale(view, SCALE, 1., OPEN_S, (0.2, 0.8, 0.2, 1.));
        fade(&ns, 1., OPEN_S, (0.2, 0.8, 0.2, 1.));
    });
}

/// A main window about to close: it stops taking clicks, fades and shrinks. Remove it after
/// `CLOSE_AFTER` (at once with Reduce motion: false).
pub fn close(window: &Window) -> bool {
    if !animates() {
        return false;
    }
    let (Some(ns), Some(view)) = (ns_window(window), ns_view_ptr(window)) else { return false };
    ns.setIgnoresMouseEvents(true);
    // CSS `ease`.
    let ease = (0.25, 0.1, 0.25, 1.);
    scale(view, 1., SCALE, CLOSE_S, ease);
    fade(&ns, 0., CLOSE_S, ease);
    true
}

fn timing(c: (f32, f32, f32, f32)) -> *mut AnyObject {
    let cls: &AnyClass = class!(CAMediaTimingFunction);
    unsafe { cls.send_message(sel!(functionWithControlPoints::::), c) }
}

/// Animate the window's alpha to `to` (its shadow with it).
fn fade(ns: &objc2_app_kit::NSWindow, to: f64, secs: f64, curve: (f32, f32, f32, f32)) {
    unsafe {
        let _: () = msg_send![class!(NSAnimationContext), beginGrouping];
        let ctx: *mut AnyObject = msg_send![class!(NSAnimationContext), currentContext];
        let _: () = msg_send![ctx, setDuration: secs];
        let _: () = msg_send![ctx, setTimingFunction: timing(curve)];
        let animator: *mut AnyObject = msg_send![ns, animator];
        let _: () = msg_send![animator, setAlphaValue: to];
        let _: () = msg_send![class!(NSAnimationContext), endGrouping];
    }
}

/// Scale the content view's layer about its centre from `from` to `to`, held at the end.
fn scale(view: *mut AnyObject, from: f64, to: f64, secs: f64, curve: (f32, f32, f32, f32)) {
    unsafe {
        let layer: *mut AnyObject = msg_send![view, layer];
        if layer.is_null() {
            return;
        }
        let b: CGRect = msg_send![layer, bounds];
        let (cx, cy) = (b.size.width / 2., b.size.height / 2.);
        let a: *mut AnyObject = msg_send![class!(CABasicAnimation), animationWithKeyPath: &*objc2_foundation::NSString::from_str("transform")];
        let fv: *mut AnyObject = msg_send![class!(NSValue), valueWithCATransform3D: scale_about(from, cx, cy)];
        let tv: *mut AnyObject = msg_send![class!(NSValue), valueWithCATransform3D: scale_about(to, cx, cy)];
        let _: () = msg_send![a, setFromValue: fv];
        let _: () = msg_send![a, setToValue: tv];
        let _: () = msg_send![a, setDuration: secs];
        let _: () = msg_send![a, setTimingFunction: timing(curve)];
        let _: () = msg_send![a, setRemovedOnCompletion: Bool::new(to == 1.)];
        let forwards = objc2_foundation::NSString::from_str("forwards");
        let _: () = msg_send![a, setFillMode: &*forwards];
        let _: () = msg_send![layer, addAnimation: a, forKey: &*objc2_foundation::NSString::from_str("midna-window")];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::core::prelude::v1::test;

    #[test]
    fn the_window_scales_about_its_centre() {
        let t = scale_about(0.96, 640., 400.).0;
        // The centre stays put; a corner moves in.
        assert_eq!((640. * t[0] + t[12], 400. * t[5] + t[13]), (640., 400.));
        assert!((0. * t[0] + t[12] - 25.6).abs() < 1e-9);
        assert_eq!(scale_about(1., 640., 400.).0[12], 0.);
    }
}
