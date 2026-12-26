//! Faces, found on this Mac by Apple's Vision framework, so crops keep heads in the picture.
#[cfg(target_os = "macos")]
pub fn find(jpeg: &[u8]) -> Vec<[f64; 4]> {
    use objc2::{rc::autoreleasepool, AnyThread};
    use objc2_foundation::{NSArray, NSData, NSDictionary};
    use objc2_vision::{VNDetectFaceRectanglesRequest, VNImageRequestHandler, VNRequest};
    autoreleasepool(|_| {
        let data = NSData::with_bytes(jpeg);
        // SAFETY: plain Vision calls on objects owned by this function; the handler and request never leave this thread.
        unsafe {
            let req = VNDetectFaceRectanglesRequest::new();
            let h = VNImageRequestHandler::initWithData_options(VNImageRequestHandler::alloc(), &data, &NSDictionary::new());
            let base: &VNRequest = &req;
            if h.performRequests_error(&NSArray::from_slice(&[base])).is_err() { return vec![]; }
            let Some(rs) = req.results() else { return vec![] };
            rs.iter().map(|f| {
                let b = f.boundingBox();
                [b.origin.x, 1.0 - b.origin.y - b.size.height, b.size.width, b.size.height]
            }).collect()
        }
    })
}
#[cfg(not(target_os = "macos"))]
pub fn find(_: &[u8]) -> Vec<[f64; 4]> { vec![] }
