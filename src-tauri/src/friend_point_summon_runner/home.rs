//! Summon-home reference identity and lifetime.

use super::*;

impl HomeReference {
    pub(super) fn validate_size(&self, size: (u32, u32)) -> Result<(), String> {
        if self.size != size || size.0 == 0 || size.1 == 0 {
            return Err("视频分辨率发生变化，请重新进入目标友情池并启动任务".into());
        }
        Ok(())
    }

    pub(super) fn matches(
        &self,
        sidecar: &mut SidecarClient,
        frame: &Path,
    ) -> AutomationResult<bool> {
        for crop in HOME_REGIONS {
            let region = NormRect {
                x: crop.x - 0.005,
                y: crop.y - 0.005,
                w: crop.w + 0.01,
                h: crop.h + 0.01,
            };
            if !sidecar
                .find_region_with_template_crop_full(
                    Some(frame),
                    self.frame.path(),
                    region,
                    crop,
                    None,
                    HOME_THRESHOLD,
                )?
                .found
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

pub(super) fn capture_frame(sidecar: &mut SidecarClient) -> AutomationResult<HomeReference> {
    let (encoded, width, height) = sidecar.get_frame_jpeg_base64(2.0)?;
    if width == 0 || height == 0 {
        return Err("视频帧尺寸无效".into());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .context("视频帧解码失败")?;
    let mut frame = tempfile::Builder::new()
        .prefix("mash-friend-home-")
        .suffix(".jpg")
        .tempfile()?;
    frame.write_all(&bytes)?;
    Ok(HomeReference {
        frame,
        size: (width, height),
    })
}

pub(super) fn can_record_home(snapshot: ProbeSnapshot) -> bool {
    snapshot.summon_shell && !snapshot.confirmation && !snapshot.result_continue_100
}
