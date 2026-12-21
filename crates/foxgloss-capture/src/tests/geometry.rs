use crate::{
    CaptureError, MonitorInfo, PixelRect as Rect, anchor_popup_near_rect, clamp_popup_to_work_area,
    crop_region, geometry::capture_desktop,
};

fn screens() -> [MonitorInfo; 2] {
    let secondary = Rect::new(-3, -1, 3, 3);
    let primary = Rect::new(0, 0, 4, 3);
    [
        MonitorInfo {
            id: 2,
            bounds: secondary,
            work_area: secondary,
            scale_factor: 1.,
            is_primary: false,
        },
        MonitorInfo {
            id: 1,
            bounds: primary,
            work_area: primary,
            scale_factor: 1.5,
            is_primary: true,
        },
    ]
}

fn desktop() -> foxgloss_core::geometry::CaptureRegion {
    capture_desktop(&screens(), |m| {
        Ok((0..m.bounds.width * m.bounds.height)
            .flat_map(|i| [m.id as u8, i as u8, 0, 255])
            .collect())
    })
    .unwrap()
}

#[test]
fn desktop_preserves_offsets_dpi_and_rgba_across_rows() {
    let image = desktop();
    assert_eq!(image.screen_origin_px, (-3, -1));
    assert_eq!((image.width, image.height, image.scale_factor), (7, 4, 1.5));
    assert_eq!(&image.image_rgba[12..16], &[0; 4]);
    let left = crop_region(&image, Rect::new(-2, 0, 2, 2), &screens()).unwrap();
    assert_eq!(left.screen_origin_px, (-2, 0));
    assert_eq!((left.width, left.height, left.scale_factor), (2, 2, 1.));
    assert_eq!(
        left.image_rgba,
        [2, 4, 0, 255, 2, 5, 0, 255, 2, 7, 0, 255, 2, 8, 0, 255]
    );
    let right = crop_region(&image, Rect::new(3, 2, 1, 1), &screens()).unwrap();
    assert_eq!(right.screen_origin_px, (3, 2));
    assert_eq!(right.scale_factor, 1.5);
    assert_eq!(right.image_rgba, [1, 11, 0, 255]);
    assert!(!screens()[0].bounds.contains((0, 0)));
    assert!(screens()[1].bounds.contains((0, 0)));
}

#[test]
fn cross_screen_crop_uses_larger_overlap_then_primary() {
    let image = desktop();
    let tied = crop_region(&image, Rect::new(-1, 1, 2, 1), &screens()).unwrap();
    assert_eq!(tied.image_rgba, [2, 8, 0, 255, 1, 4, 0, 255]);
    assert_eq!(tied.scale_factor, 1.5);
    let left = crop_region(&image, Rect::new(-2, 1, 3, 1), &screens()).unwrap();
    assert_eq!(left.scale_factor, 1.);
    let nested = crop_region(&left, Rect::new(0, 1, 1, 1), &screens()).unwrap();
    assert_eq!(nested.scale_factor, 1.5);
}

#[test]
fn rejects_empty_outside_gap_and_malformed_images() {
    let mut image = desktop();
    for rect in [
        Rect::new(-4, 0, 1, 1),
        Rect::new(0, -2, 1, 1),
        Rect::new(0, 0, 0, 1),
        Rect::new(0, 0, 1, 0),
        Rect::new(3, 2, 2, 1),
        Rect::new(3, 2, 1, 2),
        Rect::new(0, -1, 1, 1),
        Rect::new(i32::MAX, 0, u32::MAX, 1),
    ] {
        assert!(
            matches!(crop_region(&image, rect, &screens()), Err(CaptureError::CropOutOfBounds(r)) if r == rect)
        );
    }
    image.image_rgba.pop();
    assert!(matches!(
        crop_region(&image, Rect::new(0, 0, 1, 1), &screens()),
        Err(CaptureError::CaptureFailed(_))
    ));
}

#[test]
fn desktop_propagates_missing_monitor_and_capture_error() {
    assert!(matches!(
        capture_desktop(&[], |_| unreachable!()),
        Err(CaptureError::NoMonitors)
    ));
    assert!(
        matches!(capture_desktop(&screens(), |_| Err(CaptureError::CaptureFailed("xcap".into()))),
        Err(CaptureError::CaptureFailed(reason)) if reason == "xcap")
    );
}

#[test]
fn clamps_cursor_offset_to_work_area_and_fits_oversized_popups() {
    let work = Rect::new(-1920, -80, 1920, 1040);
    let popup = Rect::new(-1000, 150, 420, 280);
    assert_eq!(
        crate::popup_near_cursor((-1012, 130), (420, 280), (12, 20), work),
        popup
    );
    assert_eq!(
        crate::popup_near_cursor((-1, 953), (420, 280), (12, 20), work),
        Rect::new(-420, 680, 420, 280)
    );
    assert_eq!(clamp_popup_to_work_area(popup, work), popup);
    assert_eq!(
        clamp_popup_to_work_area(Rect::new(-5, 955, 420, 280), work),
        Rect::new(-420, 680, 420, 280)
    );
    assert_eq!(
        clamp_popup_to_work_area(Rect::new(-1930, -90, 420, 280), work),
        Rect::new(-1920, -80, 420, 280)
    );
    assert_eq!(
        clamp_popup_to_work_area(Rect::new(50, 100, 2000, 1600), work),
        work
    );
}

#[test]
fn anchors_outside_right_below_left_or_above() {
    let work = Rect::new(-1000, 0, 1000, 800);
    let anchor = |rect| anchor_popup_near_rect(rect, (200, 100), 10, work);
    assert_eq!(
        anchor(Rect::new(-600, 200, 100, 50)),
        Rect::new(-490, 175, 200, 100)
    );
    assert_eq!(
        anchor(Rect::new(-150, 200, 100, 50)),
        Rect::new(-200, 260, 200, 100)
    );
    assert_eq!(
        anchor(Rect::new(-150, 730, 100, 50)),
        Rect::new(-360, 700, 200, 100)
    );
    assert_eq!(
        anchor(Rect::new(-950, 730, 900, 50)),
        Rect::new(-600, 620, 200, 100)
    );
    assert_eq!(anchor(work), Rect::new(-600, 700, 200, 100));
    assert_eq!(anchor_popup_near_rect(work, (1200, 900), 10, work), work);
}
