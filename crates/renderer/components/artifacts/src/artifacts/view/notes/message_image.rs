//! An image that is pasted or dropped into the message box becomes a note.
//!
//! It is saved as a PNG beside the terminal's pasted images, and its row has a small picture.

use js_sys::Reflect;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{Bytes, Number};
use kangentic_ui_common::dialogs::image_compress::encode_image_file_as_png;
use kangentic_ui_common::page;
use kangentic_ui_stores_board::open::ArtifactNoteImage;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    CanvasRenderingContext2d, DataTransfer, DataTransferItem, File, HtmlCanvasElement, ImageBitmap,
};

use crate::app::ArtifactsApp;
use crate::messages::SaveImage;

/// Twice the row's 22 pixels, so it is sharp on a display at 200%.
const THUMBNAIL_PX: u32 = 44;

/// The images among the files of a paste or a drop.
#[must_use]
pub fn image_files_in(transfer: Option<&DataTransfer>) -> Vec<File> {
    let Some(files) = transfer.and_then(DataTransfer::files) else {
        return Vec::new();
    };
    let files = (0..files.length()).filter_map(|place| files.get(place));
    files
        .filter(|file| file.type_().starts_with("image/"))
        .collect()
}

/// Whether a drag holds an image. Only the types of its files can be read before the drop.
#[must_use]
pub fn drag_holds_image(transfer: Option<&DataTransfer>) -> bool {
    let Some(items) = transfer.map(DataTransfer::items) else {
        return false;
    };
    let is_image =
        |item: DataTransferItem| item.kind() == "file" && item.type_().starts_with("image/");
    (0..items.length())
        .filter_map(|place| items.get(place))
        .any(is_image)
}

/// What a browser call threw, for error reporting.
pub(in crate::artifacts::view) fn thrown(error: &JsValue) -> CaughtError {
    let error = error.dyn_ref::<js_sys::Error>();
    CaughtError {
        name: error.map(|error| String::from(error.name())),
        message: error
            .map(|error| String::from(error.message()))
            .unwrap_or_default(),
        ..CaughtError::default()
    }
}

struct Thumbnail {
    data_url: String,
    width: u32,
    height: u32,
}

async fn decode(file: &File) -> Result<ImageBitmap, JsValue> {
    let window = page::window().ok_or(JsValue::UNDEFINED)?;
    let bitmap = JsFuture::from(window.create_image_bitmap_with_blob(file)?).await?;
    bitmap.dyn_into()
}

fn draw(bitmap: &ImageBitmap) -> Result<Option<Thumbnail>, JsValue> {
    let document = page::document().ok_or(JsValue::UNDEFINED)?;
    let canvas: HtmlCanvasElement = document.create_element("canvas")?.dyn_into()?;
    canvas.set_width(THUMBNAIL_PX);
    canvas.set_height(THUMBNAIL_PX);
    let Some(context) = canvas.get_context("2d")? else {
        return Ok(None);
    };
    Reflect::set(&context, &"imageSmoothingQuality".into(), &"high".into())?;
    let context: CanvasRenderingContext2d = context.dyn_into()?;
    let (width, height) = (bitmap.width(), bitmap.height());
    // From the top left, so a tall screenshot shows its first line.
    let side = f64::from(width.min(height));
    let size = f64::from(THUMBNAIL_PX);
    context.draw_image_with_image_bitmap_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
        bitmap, 0.0, 0.0, side, side, 0.0, 0.0, size, size,
    )?;
    let data_url = canvas.to_data_url_with_type_and_encoder_options("image/webp", &0.85.into())?;
    Ok(Some(Thumbnail {
        data_url,
        width,
        height,
    }))
}

/// The small picture of an image, and the image's own size.
async fn draw_thumbnail(app: &ArtifactsApp, file: &File) -> Option<Thumbnail> {
    let drawn = match decode(file).await {
        Ok(bitmap) => {
            let drawn = draw(&bitmap);
            bitmap.close();
            drawn
        }
        Err(error) => Err(error),
    };
    drawn.unwrap_or_else(|error| {
        app.ids
            .report_failure("artifacts", "message_image", &thrown(&error));
        None
    })
}

/// `None` when the image cannot be read or saved.
pub async fn save_message_image(app: ArtifactsApp, file: File) -> Option<ArtifactNoteImage> {
    let png = encode_image_file_as_png(&file).await?;
    let drawn = draw_thumbnail(&app, &file).await?;
    let saved = app.ask(SaveImage {
        png_bytes: Bytes(png),
    });
    // The core has reported a failure, and the caller says that the image was not added.
    let path = saved.await.ok().flatten().filter(|path| !path.is_empty())?;
    Some(ArtifactNoteImage {
        path,
        thumbnail: drawn.data_url,
        width: Number::from(drawn.width),
        height: Number::from(drawn.height),
    })
}
