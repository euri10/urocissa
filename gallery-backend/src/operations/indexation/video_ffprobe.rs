use anyhow::Context;
use anyhow::Result;
use std::error::Error;
use std::process::Command;
pub fn video_width_height(info: &str, file_path: &str) -> Result<u32> {
    let command_text = match info {
        "width" => Ok("stream=width"),
        "height" => Ok("stream=height"),
        _ => Err(anyhow::Error::msg("Command error")),
    };
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "V:0", // Exclude attached cover images and select the primary video.
            "-show_entries",
            command_text?,
            "-of",
            "default=noprint_wrappers=1:nokey=1",
            file_path,
        ])
        .output()
        .context(format!(
            "Fail to spawn new command for ffmpeg: {file_path:?}"
        ))?;
    if output.status.success() {
        Ok(String::from_utf8(output.stdout)?.trim().parse::<u32>()?)
    } else {
        Err(anyhow::anyhow!(
            "ffprobe failed for {file_path:?} with status code {:?}: {}",
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

pub fn video_duration(file_path: &str) -> Result<f64, Box<dyn Error>> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
            file_path,
        ])
        .output()
        .context(format!(
            "Fail to spawn new command for ffmpeg: {file_path:?}"
        ))?;
    if output.status.success() {
        let duration_in_seconds = String::from_utf8(output.stdout)?
            .trim()
            .parse::<f64>()
            .context(format!("Fail to parse to f64: {file_path:?}"))?;
        Ok(duration_in_seconds)
    } else {
        Err(From::from(
            String::from_utf8_lossy(&output.stderr).to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::operations::indexation::generate_exif::generate_exif_for_video_path;

    #[test]
    fn video_dimensions_ignore_attached_cover() {
        if Command::new("ffmpeg").arg("-version").output().is_err()
            || Command::new("ffprobe").arg("-version").output().is_err()
        {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("video-with-cover.mp4");
        let output = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=red:s=64x32:r=2:d=1",
                "-f",
                "lavfi",
                "-i",
                "color=c=blue:s=128x96:r=1:d=1",
                "-map",
                "0:v",
                "-map",
                "1:v",
                "-c:v:0",
                "libx264",
                "-pix_fmt:v:0",
                "yuv420p",
                "-c:v:1",
                "mjpeg",
                "-frames:v:1",
                "1",
                "-disposition:v:1",
                "attached_pic",
                "-t",
                "1",
            ])
            .arg(&file)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "fixture creation failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let path = file.to_str().unwrap();
        // Ensure the fixture really has distinct video and cover dimensions.
        let output = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=width",
                "-of",
                "csv=p=0",
                path,
            ])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), "64\n128");
        assert_eq!(video_width_height("width", path).unwrap(), 64);
        assert_eq!(video_width_height("height", path).unwrap(), 32);
        let exif = generate_exif_for_video_path(&file).unwrap();
        assert_eq!(exif["codec_name"], "h264");
        assert_eq!(exif["width"], "64");
        assert_eq!(exif["height"], "32");
    }
}
