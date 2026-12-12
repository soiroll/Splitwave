//! Build cpal input/output streams (CoreAudio on macOS, WASAPI on Windows)
//! with runtime sample-format dispatch.
//!
//! Internally the pipeline uses interleaved `f32`. Other device formats are
//! converted at the stream boundary.
//!
//! Each cpal input is broadcast to N subscriber producer rings (one per output
//! that uses this input). On any ring full, that ring drops the current frame
//! rather than blocking -- non-RT safe operations are disallowed in the callback.

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{Sample, SampleFormat, StreamConfig};
use tracing::error;

use crate::audio::effects::{update_meter, MeterHandle};
use crate::audio::input_bridge::BroadcastRx;
use crate::error::{AppError, AppResult};

/// Build and start an input stream. `bridge` carries broadcast subscribers
/// at runtime; the callback drains pending add/remove commands at the top
/// of each block before broadcasting the converted-to-stereo f32 frames.
pub fn build_input_stream(
    device: &cpal::Device,
    config: &StreamConfig,
    sample_format: SampleFormat,
    src_channels: usize,
    bridge: BroadcastRx,
    meter: Option<MeterHandle>,
    err_cb: impl FnMut(cpal::StreamError) + Send + 'static,
) -> AppResult<cpal::Stream> {
    match sample_format {
        SampleFormat::F32 => build_input_callback::<f32>(
            device,
            config,
            src_channels,
            bridge,
            meter,
            |data, consume| consume(data),
            err_cb,
        ),
        SampleFormat::I16 => {
            build_input_typed::<i16>(device, config, src_channels, bridge, meter, err_cb)
        }
        SampleFormat::I32 => {
            build_input_typed::<i32>(device, config, src_channels, bridge, meter, err_cb)
        }
        SampleFormat::I8 => {
            build_input_typed::<i8>(device, config, src_channels, bridge, meter, err_cb)
        }
        SampleFormat::U8 => {
            build_input_typed::<u8>(device, config, src_channels, bridge, meter, err_cb)
        }
        SampleFormat::U16 => {
            build_input_typed::<u16>(device, config, src_channels, bridge, meter, err_cb)
        }
        SampleFormat::U32 => {
            build_input_typed::<u32>(device, config, src_channels, bridge, meter, err_cb)
        }
        SampleFormat::F64 => {
            build_input_typed::<f64>(device, config, src_channels, bridge, meter, err_cb)
        }
        fmt => Err(AppError::Validation(format!(
            "unsupported input sample format: {fmt:?}"
        ))),
    }
}

fn build_input_typed<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    src_channels: usize,
    bridge: BroadcastRx,
    meter: Option<MeterHandle>,
    err_cb: impl FnMut(cpal::StreamError) + Send + 'static,
) -> AppResult<cpal::Stream>
where
    T: Sample + cpal::SizedSample + Send + 'static,
    f32: cpal::FromSample<T>,
{
    let mut staging: Vec<f32> = vec![0.0; 16384];
    build_input_callback::<T>(
        device,
        config,
        src_channels,
        bridge,
        meter,
        move |data, consume| {
            if staging.len() < data.len() {
                staging.resize(data.len(), 0.0);
            }
            let converted = &mut staging[..data.len()];
            for (out, &sample) in converted.iter_mut().zip(data) {
                *out = sample.to_sample::<f32>();
            }
            consume(converted);
        },
        err_cb,
    )
}

fn build_input_callback<T: cpal::SizedSample>(
    device: &cpal::Device,
    config: &StreamConfig,
    src_channels: usize,
    mut bridge: BroadcastRx,
    meter: Option<MeterHandle>,
    mut with_f32: impl FnMut(&[T], &mut dyn FnMut(&[f32])) + Send + 'static,
    err_cb: impl FnMut(cpal::StreamError) + Send + 'static,
) -> AppResult<cpal::Stream> {
    let stream = device
        .build_input_stream::<T, _, _>(
            config,
            move |data, _| {
                bridge.apply_commands();
                if src_channels == 0 || data.is_empty() {
                    return;
                }
                with_f32(data, &mut |samples| {
                    if let Some(m) = &meter {
                        update_meter(m, samples, src_channels);
                    }
                    bridge.broadcast(samples);
                });
            },
            err_cb,
            None,
        )
        .map_err(|e| AppError::Stream(format!("input build: {e}")))?;
    stream
        .play()
        .map_err(|e| AppError::Stream(format!("input play: {e}")))?;
    Ok(stream)
}

/// Build and start an output stream. `fill` writes every sample in its f32 slice.
pub fn build_output_stream<F>(
    device: &cpal::Device,
    config: &StreamConfig,
    sample_format: SampleFormat,
    out_channels: usize,
    mut fill: F,
    err_cb: impl FnMut(cpal::StreamError) + Send + 'static,
) -> AppResult<cpal::Stream>
where
    F: FnMut(&mut [f32], usize) + Send + 'static,
{
    match sample_format {
        SampleFormat::F32 => {
            let block_samples = output_block_samples(config, out_channels);
            start_output(
                device,
                config,
                move |data: &mut [f32]| {
                    if out_channels != 0 {
                        for chunk in data.chunks_mut(block_samples) {
                            fill_output_chunk(chunk, out_channels, &mut fill);
                        }
                    }
                },
                err_cb,
            )
        }
        SampleFormat::I16 => {
            build_output_typed::<i16, _>(device, config, out_channels, fill, err_cb)
        }
        SampleFormat::I32 => {
            build_output_typed::<i32, _>(device, config, out_channels, fill, err_cb)
        }
        SampleFormat::I8 => build_output_typed::<i8, _>(device, config, out_channels, fill, err_cb),
        SampleFormat::U8 => build_output_typed::<u8, _>(device, config, out_channels, fill, err_cb),
        SampleFormat::U16 => {
            build_output_typed::<u16, _>(device, config, out_channels, fill, err_cb)
        }
        SampleFormat::U32 => {
            build_output_typed::<u32, _>(device, config, out_channels, fill, err_cb)
        }
        SampleFormat::F64 => {
            build_output_typed::<f64, _>(device, config, out_channels, fill, err_cb)
        }
        fmt => Err(AppError::Validation(format!(
            "unsupported output sample format: {fmt:?}"
        ))),
    }
}

fn build_output_typed<T, F>(
    device: &cpal::Device,
    config: &StreamConfig,
    out_channels: usize,
    mut fill: F,
    err_cb: impl FnMut(cpal::StreamError) + Send + 'static,
) -> AppResult<cpal::Stream>
where
    T: Sample + cpal::SizedSample + cpal::FromSample<f32> + Send + 'static,
    F: FnMut(&mut [f32], usize) + Send + 'static,
{
    let mut buf = vec![0.0; output_block_samples(config, out_channels)];
    start_output::<T>(
        device,
        config,
        move |data| {
            if out_channels != 0 {
                render_output_chunks(data, &mut buf, out_channels, &mut fill, T::from_sample);
            }
        },
        err_cb,
    )
}

fn output_block_samples(config: &StreamConfig, channels: usize) -> usize {
    let frames = match config.buffer_size {
        cpal::BufferSize::Fixed(frames) => frames as usize,
        cpal::BufferSize::Default => 1024,
    };
    frames.max(1) * channels.max(1)
}

fn start_output<T: cpal::SizedSample>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut render: impl FnMut(&mut [T]) + Send + 'static,
    err_cb: impl FnMut(cpal::StreamError) + Send + 'static,
) -> AppResult<cpal::Stream> {
    let stream = device
        .build_output_stream::<T, _, _>(config, move |data, _| render(data), err_cb, None)
        .map_err(|e| {
            let device_name = device.name().unwrap_or_else(|_| "<unknown>".into());
            error!(
                device = %device_name,
                requested_sample_rate = config.sample_rate.0,
                requested_channels = config.channels,
                buffer_size = ?config.buffer_size,
                cpal_error_variant = ?e,
                cpal_error_display = %e,
                "build_output_stream failed"
            );
            AppError::Stream(format!("output build: {e}"))
        })?;
    stream
        .play()
        .map_err(|e| AppError::Stream(format!("output play: {e}")))?;
    Ok(stream)
}

fn fill_output_chunk(
    chunk: &mut [f32],
    channels: usize,
    fill: &mut impl FnMut(&mut [f32], usize),
) {
    let frames = chunk.len() / channels;
    let (samples, tail) = chunk.split_at_mut(frames * channels);
    fill(samples, frames);
    tail.fill(0.0);
}

fn render_output_chunks<T>(
    data: &mut [T],
    scratch: &mut [f32],
    channels: usize,
    fill: &mut impl FnMut(&mut [f32], usize),
    convert: impl Fn(f32) -> T,
) {
    for chunk in data.chunks_mut(scratch.len()) {
        let converted = &mut scratch[..chunk.len()];
        fill_output_chunk(converted, channels, fill);
        for (output, &sample) in chunk.iter_mut().zip(converted.iter()) {
            *output = convert(sample);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::render_output_chunks;

    #[test]
    fn renders_each_complete_frame_once_when_output_exceeds_scratch() {
        let mut output = [99.0; 11];
        let mut scratch = [99.0; 4];
        let mut next_frame = 1;
        render_output_chunks(
            &mut output,
            &mut scratch,
            2,
            &mut |chunk, frames| {
                assert_eq!(chunk.len(), frames * 2);
                for frame in chunk.chunks_exact_mut(2) {
                    frame.fill(next_frame as f32);
                    next_frame += 1;
                }
            },
            |sample| sample,
        );
        assert_eq!(output, [1., 1., 2., 2., 3., 3., 4., 4., 5., 5., 0.]);
    }
}
