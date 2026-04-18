use anyhow::{bail, Context, Result};
use clap::Parser;
use opencv::{
    core::{self, Mat, Point, Point2f, Rect, Size, Vector},
    imgcodecs,
    imgproc,
    prelude::*,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process,
};

#[derive(Parser)]
#[command(name = "image-extract", about = "Extract photographs from scanned images or collages")]
struct Args {
    /// Input image file
    input: PathBuf,

    /// Output directory for extracted photos
    output: PathBuf,

    /// Also save a scaled copy: --size frameo=1280x800 (repeatable)
    #[arg(long = "size", value_parser = parse_size_spec)]
    sizes: Vec<SizeSpec>,
}

#[derive(Clone, Debug)]
struct SizeSpec {
    name: String,
    width: u32,
    height: u32,
}

fn parse_size_spec(s: &str) -> std::result::Result<SizeSpec, String> {
    let (name, dims) = s
        .split_once('=')
        .ok_or_else(|| format!("expected name=WxH, got: {s}"))?;
    let (w, h) = dims
        .split_once('x')
        .ok_or_else(|| format!("expected WxH, got: {dims}"))?;
    Ok(SizeSpec {
        name: name.to_string(),
        width: w.parse().map_err(|e| format!("invalid width: {e}"))?,
        height: h.parse().map_err(|e| format!("invalid height: {e}"))?,
    })
}

fn main() {
    let args = Args::parse();
    match run(args) {
        Ok(0) => process::exit(1),
        Ok(_) => process::exit(0),
        Err(e) => {
            eprintln!("error: {e:#}");
            process::exit(2);
        }
    }
}

fn run(args: Args) -> Result<usize> {
    let input_str = args.input.to_str().context("non-UTF-8 input path")?;
    let img = imgcodecs::imread(input_str, imgcodecs::IMREAD_COLOR)?;
    if img.empty() {
        bail!("could not read image: {}", args.input.display());
    }

    let stem = args
        .input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("photo");

    let photos = extract_photos(&img)?;
    if photos.is_empty() {
        return Ok(0);
    }

    // With --size flags: write full res to output/full/ and variants to output/<name>/
    // Without: write directly to output/
    let use_subdirs = !args.sizes.is_empty();
    let full_dir = if use_subdirs {
        let d = args.output.join("full");
        fs::create_dir_all(&d)?;
        d
    } else {
        fs::create_dir_all(&args.output)?;
        args.output.clone()
    };

    let sized_dirs: Vec<(PathBuf, u32, u32)> = args
        .sizes
        .iter()
        .map(|s| {
            let d = args.output.join(&s.name);
            fs::create_dir_all(&d)?;
            Ok((d, s.width, s.height))
        })
        .collect::<Result<_>>()?;

    for (i, photo) in photos.iter().enumerate() {
        let photo = rotate_if_portrait(photo)?;
        let filename = format!("{stem}_photo_{}.jpg", i + 1);

        let full_path = full_dir.join(&filename);
        save_jpeg(&photo, &full_path)?;
        println!("{}", full_path.display());

        for (dir, max_w, max_h) in &sized_dirs {
            let scaled = resize_to_fit(&photo, *max_w, *max_h)?;
            let p = dir.join(&filename);
            save_jpeg(&scaled, &p)?;
            println!("{}", p.display());
        }
    }

    Ok(photos.len())
}

fn extract_photos(img: &Mat) -> Result<Vec<Mat>> {
    let img_area = (img.rows() * img.cols()) as f64;

    let mut gray = Mat::default();
    imgproc::cvt_color(img, &mut gray, imgproc::COLOR_BGR2GRAY, 0)?;

    let mut inverted = Mat::default();
    core::bitwise_not(&gray, &mut inverted, &core::no_array())?;

    let mut binary = Mat::default();
    imgproc::threshold(&inverted, &mut binary, 30.0, 255.0, imgproc::THRESH_BINARY)?;

    // Close: fills gaps inside photo regions
    let close_kernel = imgproc::get_structuring_element(
        imgproc::MORPH_RECT,
        Size::new(15, 15),
        Point::new(-1, -1),
    )?;
    let mut closed = Mat::default();
    imgproc::morphology_ex(
        &binary,
        &mut closed,
        imgproc::MORPH_CLOSE,
        &close_kernel,
        Point::new(-1, -1),
        1,
        core::BORDER_CONSTANT,
        imgproc::morphology_default_border_value()?,
    )?;

    // Open: removes small noise blobs
    let open_kernel = imgproc::get_structuring_element(
        imgproc::MORPH_RECT,
        Size::new(5, 5),
        Point::new(-1, -1),
    )?;
    let mut opened = Mat::default();
    imgproc::morphology_ex(
        &closed,
        &mut opened,
        imgproc::MORPH_OPEN,
        &open_kernel,
        Point::new(-1, -1),
        1,
        core::BORDER_CONSTANT,
        imgproc::morphology_default_border_value()?,
    )?;

    let mut contours: Vector<Vector<Point>> = Vector::new();
    imgproc::find_contours(
        &opened,
        &mut contours,
        imgproc::RETR_EXTERNAL,
        imgproc::CHAIN_APPROX_SIMPLE,
        Point::new(0, 0),
    )?;

    let mut accepted: Vec<(Rect, Vector<Point>)> = Vec::new();

    for contour in contours.iter() {
        let area = imgproc::contour_area(&contour, false)?;
        let ratio = area / img_area;
        if !(0.01..=0.90).contains(&ratio) {
            continue;
        }

        let bbox = imgproc::bounding_rect(&contour)?;
        let (w, h) = (bbox.width as f64, bbox.height as f64);
        if w < 200.0 || h < 200.0 {
            continue;
        }

        let aspect = w / h;
        if !(0.2..=5.0).contains(&aspect) {
            continue;
        }

        // Fill ratio: contour area vs bounding box area
        if area / (w * h) < 0.6 {
            continue;
        }

        if accepted.iter().any(|(r, _)| rect_iou(*r, bbox) > 0.3) {
            continue;
        }

        accepted.push((bbox, contour));
    }

    let mut photos = Vec::new();
    for (bbox, contour) in accepted {
        let photo = match correct_perspective(img, &contour) {
            Ok(Some(warped)) => warped,
            _ => Mat::roi(img, bbox)?.try_clone()?,
        };
        photos.push(photo);
    }

    Ok(photos)
}

fn correct_perspective(img: &Mat, contour: &Vector<Point>) -> Result<Option<Mat>> {
    let mut pts_2f: Vector<Point2f> = Vector::new();
    for p in contour.iter() {
        pts_2f.push(Point2f::new(p.x as f32, p.y as f32));
    }

    let rotated = imgproc::min_area_rect(&pts_2f)?;
    let mut box_mat = Mat::default();
    imgproc::box_points(rotated, &mut box_mat)?;

    let mut corners = [Point2f::default(); 4];
    for i in 0..4i32 {
        corners[i as usize] = Point2f::new(
            *box_mat.at_2d::<f32>(i, 0)?,
            *box_mat.at_2d::<f32>(i, 1)?,
        );
    }

    let [tl, tr, br, bl] = order_points(corners);

    let max_w = pt_dist(br, bl).max(pt_dist(tr, tl)) as i32;
    let max_h = pt_dist(tr, br).max(pt_dist(tl, bl)) as i32;

    if max_w <= 0 || max_h <= 0 {
        return Ok(None);
    }

    let mut src: Vector<Point2f> = Vector::new();
    src.push(tl); src.push(tr); src.push(br); src.push(bl);

    let mut dst: Vector<Point2f> = Vector::new();
    dst.push(Point2f::new(0.0, 0.0));
    dst.push(Point2f::new((max_w - 1) as f32, 0.0));
    dst.push(Point2f::new((max_w - 1) as f32, (max_h - 1) as f32));
    dst.push(Point2f::new(0.0, (max_h - 1) as f32));

    let m = imgproc::get_perspective_transform(&src, &dst, core::DECOMP_LU)?;
    let mut warped = Mat::default();
    imgproc::warp_perspective(
        img,
        &mut warped,
        &m,
        Size::new(max_w, max_h),
        imgproc::INTER_LINEAR,
        core::BORDER_CONSTANT,
        core::Scalar::default(),
    )?;

    Ok(Some(warped))
}

fn order_points(pts: [Point2f; 4]) -> [Point2f; 4] {
    let (mut tl, mut br) = (pts[0], pts[0]);
    let (mut tr, mut bl) = (pts[0], pts[0]);
    let (mut min_sum, mut max_sum) = (f32::MAX, f32::MIN);
    let (mut min_diff, mut max_diff) = (f32::MAX, f32::MIN);

    for p in pts {
        let sum = p.x + p.y;
        let diff = p.y - p.x;
        if sum < min_sum { min_sum = sum; tl = p; }
        if sum > max_sum { max_sum = sum; br = p; }
        if diff < min_diff { min_diff = diff; tr = p; }
        if diff > max_diff { max_diff = diff; bl = p; }
    }

    [tl, tr, br, bl]
}

fn pt_dist(a: Point2f, b: Point2f) -> f32 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    (dx * dx + dy * dy).sqrt()
}

fn rect_iou(a: Rect, b: Rect) -> f64 {
    let ix = a.x.max(b.x);
    let iy = a.y.max(b.y);
    let ix2 = (a.x + a.width).min(b.x + b.width);
    let iy2 = (a.y + a.height).min(b.y + b.height);

    if ix2 <= ix || iy2 <= iy {
        return 0.0;
    }

    let intersection = ((ix2 - ix) * (iy2 - iy)) as f64;
    let union = (a.width * a.height + b.width * b.height) as f64 - intersection;
    intersection / union
}

fn rotate_if_portrait(img: &Mat) -> Result<Mat> {
    if img.rows() > img.cols() {
        let mut rotated = Mat::default();
        core::rotate(img, &mut rotated, core::ROTATE_90_CLOCKWISE)?;
        Ok(rotated)
    } else {
        Ok(img.try_clone()?)
    }
}

fn resize_to_fit(img: &Mat, max_w: u32, max_h: u32) -> Result<Mat> {
    let w = img.cols() as f64;
    let h = img.rows() as f64;
    let scale = (max_w as f64 / w).min(max_h as f64 / h);

    if scale >= 1.0 {
        return Ok(img.try_clone()?);
    }

    let new_w = (w * scale).round() as i32;
    let new_h = (h * scale).round() as i32;
    let mut resized = Mat::default();
    imgproc::resize(
        img,
        &mut resized,
        Size::new(new_w, new_h),
        0.0,
        0.0,
        imgproc::INTER_AREA,
    )?;
    Ok(resized)
}

fn save_jpeg(img: &Mat, path: &Path) -> Result<()> {
    let mut params: Vector<i32> = Vector::new();
    params.push(imgcodecs::IMWRITE_JPEG_QUALITY);
    params.push(95);
    imgcodecs::imwrite(
        path.to_str().context("non-UTF-8 output path")?,
        img,
        &params,
    )?;
    Ok(())
}
