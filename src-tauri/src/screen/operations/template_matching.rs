//! Arbitrary template-file matching operations.

use super::*;

impl SidecarClient {
    /// Search for an arbitrary grayscale template file within a region.
    #[allow(dead_code)]
    pub fn find_region(
        &mut self,
        image_path: Option<&Path>,
        template_path: &Path,
        region: NormRect,
        threshold: f64,
    ) -> Result<Option<Point>, CvError> {
        let mut req = request(
            SidecarCommand::FindRegion,
            serde_json::json!({
                "templatePath": template_path.to_string_lossy(),
                "region": {
                    "x": region.x,
                    "y": region.y,
                    "w": region.w,
                    "h": region.h,
                },
                "threshold": threshold,
            }),
        )?;
        Self::add_image_path(&mut req, image_path);
        let resp = self.send_recv(&req)?;
        if let Some(err) = resp.get("error").and_then(|value| value.as_str()) {
            return Err(format!("find_region({}): {err}", template_path.display()).into());
        }
        if resp["found"].as_bool().unwrap_or(false) {
            let x = resp["x"].as_f64().unwrap_or(0.0);
            let y = resp["y"].as_f64().unwrap_or(0.0);
            Ok(Some(Point::new(x, y)))
        } else {
            Ok(None)
        }
    }

    /// Match a card while ignoring transparent UI overlays in the template.
    pub fn find_masked_region(
        &mut self,
        image_path: &Path,
        template_path: &Path,
        region: NormRect,
        template_size: (u32, u32),
        threshold: f64,
    ) -> Result<Option<Point>, CvError> {
        let mut req = request(
            SidecarCommand::FindRegion,
            serde_json::json!({
                "templatePath":template_path.to_string_lossy(),"region":region,
                "templateSize":{"w":template_size.0,"h":template_size.1},
                "scales":[1.0],"alphaMask":true,"threshold":threshold,
            }),
        )?;
        Self::add_image_path(&mut req, Some(image_path));
        let resp = self.send_recv(&req)?;
        if let Some(error) = resp.get("error").and_then(|e| e.as_str()) {
            return Err(error.to_owned().into());
        }
        if !resp["found"].as_bool().unwrap_or(false) {
            return Ok(None);
        }
        let x = resp["x"].as_f64().ok_or("模板坐标缺失")?;
        let y = resp["y"].as_f64().ok_or("模板坐标缺失")?;
        Ok(Some(Point::new(x, y)))
    }

    /// Resize an outfit template to one fixed pixel size and match it once.
    /// The sidecar returns the score even below `threshold` for diagnostics.
    pub fn find_region_with_template_size(
        &mut self,
        image_path: Option<&Path>,
        template_path: &Path,
        region: NormRect,
        threshold: f64,
        template_size: (u32, u32),
    ) -> Result<ElementMatch, CvError> {
        let mut req = request(
            SidecarCommand::FindRegion,
            serde_json::json!({
                "templatePath": template_path.to_string_lossy(),
                "region": {
                    "x": region.x,
                    "y": region.y,
                    "w": region.w,
                    "h": region.h,
                },
                "threshold": threshold,
                "templateSize": { "w": template_size.0, "h": template_size.1 },
                "alphaMask": true,
                "alphaBackground": 224,
            }),
        )?;
        Self::add_image_path(&mut req, image_path);
        let resp = self.send_recv(&req)?;
        if let Some(err) = resp.get("error").and_then(|value| value.as_str()) {
            return Err(format!(
                "find_region_with_template_size({}): {err}",
                template_path.display()
            )
            .into());
        }
        let found = resp["found"].as_bool().unwrap_or(false);
        let score = resp["score"].as_f64().unwrap_or(0.0);
        let x = resp["x"].as_f64().unwrap_or(0.0);
        let y = resp["y"].as_f64().unwrap_or(0.0);
        let region = resp.get("region").and_then(|region| {
            Some(NormRect {
                x: region.get("x")?.as_f64()?,
                y: region.get("y")?.as_f64()?,
                w: region.get("w")?.as_f64()?,
                h: region.get("h")?.as_f64()?,
            })
        });
        Ok(ElementMatch {
            found,
            x,
            y,
            score,
            region,
        })
    }

    /// Search for an arbitrary template file after cropping the template.
    #[allow(dead_code)]
    pub fn find_region_with_template_crop(
        &mut self,
        image_path: Option<&Path>,
        template_path: &Path,
        region: NormRect,
        template_crop: NormRect,
        template_size: Option<(u32, u32)>,
        threshold: f64,
    ) -> Result<Option<Point>, CvError> {
        let mut req = request(
            SidecarCommand::FindRegion,
            serde_json::json!({
                "templatePath": template_path.to_string_lossy(),
                "region": {
                    "x": region.x,
                    "y": region.y,
                    "w": region.w,
                    "h": region.h,
                },
                "templateCrop": {
                    "x": template_crop.x,
                    "y": template_crop.y,
                    "w": template_crop.w,
                    "h": template_crop.h,
                },
                "threshold": threshold,
            }),
        )?;
        if let Some((width, height)) = template_size {
            if let Some(object) = req.as_object_mut() {
                object.insert(
                    "templateSize".into(),
                    serde_json::json!({ "w": width, "h": height }),
                );
            }
        }
        Self::add_image_path(&mut req, image_path);
        let resp = self.send_recv(&req)?;
        if let Some(err) = resp.get("error").and_then(|value| value.as_str()) {
            return Err(format!("find_region({}): {err}", template_path.display()).into());
        }
        if resp["found"].as_bool().unwrap_or(false) {
            let x = resp["x"].as_f64().unwrap_or(0.0);
            let y = resp["y"].as_f64().unwrap_or(0.0);
            Ok(Some(Point::new(x, y)))
        } else {
            Ok(None)
        }
    }

    /// Search for an arbitrary template file after cropping the template,
    /// returning the raw match payload even when it misses the threshold.
    #[allow(dead_code)]
    pub fn find_region_with_template_crop_full(
        &mut self,
        image_path: Option<&Path>,
        template_path: &Path,
        region: NormRect,
        template_crop: NormRect,
        template_size: Option<(u32, u32)>,
        threshold: f64,
    ) -> Result<ElementMatch, CvError> {
        let mut req = request(
            SidecarCommand::FindRegion,
            serde_json::json!({
                "templatePath": template_path.to_string_lossy(),
                "region": {
                    "x": region.x,
                    "y": region.y,
                    "w": region.w,
                    "h": region.h,
                },
                "templateCrop": {
                    "x": template_crop.x,
                    "y": template_crop.y,
                    "w": template_crop.w,
                    "h": template_crop.h,
                },
                "threshold": threshold,
            }),
        )?;
        if let Some((width, height)) = template_size {
            if let Some(object) = req.as_object_mut() {
                object.insert(
                    "templateSize".into(),
                    serde_json::json!({ "w": width, "h": height }),
                );
            }
        }
        Self::add_image_path(&mut req, image_path);
        let resp = self.send_recv(&req)?;
        if let Some(err) = resp.get("error").and_then(|value| value.as_str()) {
            return Err(format!("find_region({}): {err}", template_path.display()).into());
        }
        let found = resp["found"].as_bool().unwrap_or(false);
        let score = resp["score"].as_f64().unwrap_or(0.0);
        let x = resp["x"].as_f64().unwrap_or(0.0);
        let y = resp["y"].as_f64().unwrap_or(0.0);
        let region = resp.get("region").and_then(|region| {
            Some(NormRect {
                x: region.get("x")?.as_f64()?,
                y: region.get("y")?.as_f64()?,
                w: region.get("w")?.as_f64()?,
                h: region.get("h")?.as_f64()?,
            })
        });
        Ok(ElementMatch {
            found,
            x,
            y,
            score,
            region,
        })
    }
}
