/*
 * Forma Trimmed FFmpeg 7.1 LTS Static Link & Runtime Smoke Test (C17)
 *
 * Compiled and linked directly against the built dev bundle (include/ + lib/)
 * using the exact link_libs and system_libs from manifest.json.
 *
 * Verifies at link time and runtime:
 *   1. All 6 FFmpeg libraries (avfilter, avformat, avcodec, swscale, swresample, avutil)
 *   2. All 15 Forma encoders (+ rawvideo + libwebp_anim)
 *   3. Real codec initialization (avcodec_open2) for every external static codec library:
 *      libx264, libvpx-vp9, libwebp, libmp3lame, libopus, libvorbis, png (zlib), libdav1d (AV1)
 *   4. All curated practical video/image/audio decoders (including HEVC & software AV1)
 *   5. All required muxers (including ipod for .m4a, webp, image2, rawvideo) & extension guessing
 *   6. All required demuxers, bitstream filters, protocols (file), and avfilters
 *   7. Real avfilter_graph_parse2 checks on Forma's animated GIF & video-edit filtergraphs
 */

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <libavcodec/avcodec.h>
#include <libavcodec/bsf.h>
#include <libavfilter/avfilter.h>
#include <libavformat/avformat.h>
#include <libavformat/avio.h>
#include <libavutil/avutil.h>
#include <libavutil/channel_layout.h>
#include <libavutil/error.h>
#include <libavutil/opt.h>
#include <libavutil/pixfmt.h>
#include <libavutil/samplefmt.h>
#include <libswresample/swresample.h>
#include <libswscale/swscale.h>

static int g_failures = 0;

static void check_fail(const char *category, const char *name, const char *detail) {
    fprintf(stderr, "[FAIL] %s: %s (%s)\n", category, name, detail);
    g_failures++;
}

static void check_encoder(const char *name) {
    const AVCodec *codec = avcodec_find_encoder_by_name(name);
    if (!codec) {
        check_fail("encoder", name, "not found");
    }
}

static void check_decoder(const char *name) {
    const AVCodec *codec = avcodec_find_decoder_by_name(name);
    if (!codec) {
        check_fail("decoder", name, "not found");
    }
}

static void check_muxer(const char *name) {
    const AVOutputFormat *fmt = av_guess_format(name, NULL, NULL);
    if (!fmt) {
        check_fail("muxer", name, "not found");
    }
}

static void check_output_filename(const char *filename) {
    const AVOutputFormat *fmt = av_guess_format(NULL, filename, NULL);
    if (!fmt) {
        check_fail("muxer-by-ext", filename, "av_guess_format returned NULL");
    }
}

static void check_demuxer(const char *name) {
    const AVInputFormat *fmt = av_find_input_format(name);
    if (!fmt) {
        check_fail("demuxer", name, "not found");
    }
}

static void check_bsf(const char *name) {
    const AVBitStreamFilter *bsf = av_bsf_get_by_name(name);
    if (!bsf) {
        check_fail("bsf", name, "not found");
    }
}

static void check_filter(const char *name) {
    const AVFilter *flt = avfilter_get_by_name(name);
    if (!flt) {
        check_fail("filter", name, "not found");
    }
}

static void check_protocol(const char *name, int output) {
    void *opaque = NULL;
    const char *proto = NULL;
    while ((proto = avio_enum_protocols(&opaque, output)) != NULL) {
        if (strcmp(proto, name) == 0) {
            return;
        }
    }
    check_fail(output ? "protocol-out" : "protocol-in", name, "not found");
}

static void check_parser(enum AVCodecID codec_id, const char *name) {
    AVCodecParserContext *parser = av_parser_init(codec_id);
    if (!parser) {
        check_fail("parser", name, "av_parser_init returned NULL");
        return;
    }
    av_parser_close(parser);
}

static void check_video_encoder_open(const char *name, enum AVPixelFormat fallback_pix_fmt) {
    const AVCodec *codec = avcodec_find_encoder_by_name(name);
    if (!codec) {
        check_fail("open-video-enc", name, "encoder missing");
        return;
    }
    AVCodecContext *ctx = avcodec_alloc_context3(codec);
    if (!ctx) {
        check_fail("open-video-enc", name, "avcodec_alloc_context3 failed");
        return;
    }
    ctx->width = 64;
    ctx->height = 64;
    ctx->time_base = (AVRational){1, 30};
    ctx->framerate = (AVRational){30, 1};

    const enum AVPixelFormat *pix_fmts = NULL;
    int num_pix_fmts = 0;
    if (avcodec_get_supported_config(ctx, codec, AV_CODEC_CONFIG_PIX_FORMAT, 0,
                                     (const void **)&pix_fmts, &num_pix_fmts) >= 0 &&
        pix_fmts && num_pix_fmts > 0) {
        ctx->pix_fmt = pix_fmts[0];
    } else {
        ctx->pix_fmt = fallback_pix_fmt;
    }
    if (strcmp(name, "mjpeg") == 0) {
        ctx->strict_std_compliance = FF_COMPLIANCE_UNOFFICIAL;
    }

    int ret = avcodec_open2(ctx, codec, NULL);
    if (ret < 0) {
        char errbuf[AV_ERROR_MAX_STRING_SIZE] = {0};
        av_strerror(ret, errbuf, sizeof(errbuf));
        check_fail("open-video-enc", name, errbuf);
    }
    avcodec_free_context(&ctx);
}

static void check_audio_encoder_open(const char *name, int sample_rate) {
    const AVCodec *codec = avcodec_find_encoder_by_name(name);
    if (!codec) {
        check_fail("open-audio-enc", name, "encoder missing");
        return;
    }
    AVCodecContext *ctx = avcodec_alloc_context3(codec);
    if (!ctx) {
        check_fail("open-audio-enc", name, "avcodec_alloc_context3 failed");
        return;
    }
    ctx->sample_rate = sample_rate;
    av_channel_layout_default(&ctx->ch_layout, 2);

    const enum AVSampleFormat *sample_fmts = NULL;
    int num_sample_fmts = 0;
    if (avcodec_get_supported_config(ctx, codec, AV_CODEC_CONFIG_SAMPLE_FORMAT, 0,
                                     (const void **)&sample_fmts, &num_sample_fmts) >= 0 &&
        sample_fmts && num_sample_fmts > 0) {
        ctx->sample_fmt = sample_fmts[0];
    } else {
        ctx->sample_fmt = AV_SAMPLE_FMT_FLTP;
    }
    ctx->bit_rate = 128000;

    int ret = avcodec_open2(ctx, codec, NULL);
    if (ret < 0) {
        char errbuf[AV_ERROR_MAX_STRING_SIZE] = {0};
        av_strerror(ret, errbuf, sizeof(errbuf));
        check_fail("open-audio-enc", name, errbuf);
    }
    avcodec_free_context(&ctx);
}

static void check_decoder_open(const char *name) {
    const AVCodec *codec = avcodec_find_decoder_by_name(name);
    if (!codec) {
        check_fail("open-decoder", name, "decoder missing");
        return;
    }
    AVCodecContext *ctx = avcodec_alloc_context3(codec);
    if (!ctx) {
        check_fail("open-decoder", name, "avcodec_alloc_context3 failed");
        return;
    }
    int ret = avcodec_open2(ctx, codec, NULL);
    if (ret < 0) {
        char errbuf[AV_ERROR_MAX_STRING_SIZE] = {0};
        av_strerror(ret, errbuf, sizeof(errbuf));
        check_fail("open-decoder", name, errbuf);
    }
    avcodec_free_context(&ctx);
}

static void check_filtergraph_parse(const char *label, const char *desc) {
    AVFilterGraph *graph = avfilter_graph_alloc();
    if (!graph) {
        check_fail("filtergraph", label, "avfilter_graph_alloc failed");
        return;
    }
    AVFilterInOut *inputs = NULL;
    AVFilterInOut *outputs = NULL;
    int ret = avfilter_graph_parse2(graph, desc, &inputs, &outputs);
    if (ret < 0) {
        char errbuf[AV_ERROR_MAX_STRING_SIZE] = {0};
        av_strerror(ret, errbuf, sizeof(errbuf));
        check_fail("filtergraph", label, errbuf);
    }
    avfilter_inout_free(&inputs);
    avfilter_inout_free(&outputs);
    avfilter_graph_free(&graph);
}

int main(void) {
    av_log_set_level(AV_LOG_ERROR);

    printf("Forma FFmpeg static bundle smoke test\n");
    printf("  libavutil:     %u.%u.%u\n",
           AV_VERSION_MAJOR(avutil_version()),
           AV_VERSION_MINOR(avutil_version()),
           AV_VERSION_MICRO(avutil_version()));
    printf("  libavcodec:    %u.%u.%u\n",
           AV_VERSION_MAJOR(avcodec_version()),
           AV_VERSION_MINOR(avcodec_version()),
           AV_VERSION_MICRO(avcodec_version()));
    printf("  libavformat:   %u.%u.%u\n",
           AV_VERSION_MAJOR(avformat_version()),
           AV_VERSION_MINOR(avformat_version()),
           AV_VERSION_MICRO(avformat_version()));
    printf("  libavfilter:   %u.%u.%u\n",
           AV_VERSION_MAJOR(avfilter_version()),
           AV_VERSION_MINOR(avfilter_version()),
           AV_VERSION_MICRO(avfilter_version()));
    printf("  libswscale:    %u.%u.%u\n",
           AV_VERSION_MAJOR(swscale_version()),
           AV_VERSION_MINOR(swscale_version()),
           AV_VERSION_MICRO(swscale_version()));
    printf("  libswresample: %u.%u.%u\n",
           AV_VERSION_MAJOR(swresample_version()),
           AV_VERSION_MINOR(swresample_version()),
           AV_VERSION_MICRO(swresample_version()));

    /* Link & exercise libswscale and libswresample directly */
    struct SwsContext *sws = sws_getContext(
        64, 64, AV_PIX_FMT_YUV420P,
        152, 86, AV_PIX_FMT_RGBA,
        SWS_LANCZOS, NULL, NULL, NULL);
    if (!sws) {
        check_fail("swscale", "sws_getContext", "returned NULL");
    } else {
        sws_freeContext(sws);
    }

    SwrContext *swr = swr_alloc();
    if (!swr) {
        check_fail("swresample", "swr_alloc", "returned NULL");
    } else {
        swr_free(&swr);
    }

    /* 1. All 15 Forma encoders (+ libwebp_anim + rawvideo) */
    const char *encoders[] = {
        "mjpeg", "png", "libwebp", "libwebp_anim", "bmp", "tiff", "gif",
        "libx264", "aac", "libvpx-vp9", "libopus", "mpeg4",
        "libmp3lame", "pcm_s16le", "flac", "libvorbis", "rawvideo"
    };
    for (size_t i = 0; i < sizeof(encoders) / sizeof(encoders[0]); i++) {
        check_encoder(encoders[i]);
    }

    /* 2. Curated practical decoders (including HEVC & software AV1 via libdav1d) */
    const char *decoders[] = {
        "h264", "hevc", "vp8", "vp9", "libdav1d",
        "mpeg4", "mpeg2video", "prores",
        "mjpeg", "png", "webp", "bmp", "tiff", "gif", "rawvideo",
        "aac", "mp3", "mp3float", "opus", "vorbis", "flac", "ac3", "eac3", "alac",
        "pcm_s16le", "pcm_s16be", "pcm_s24le", "pcm_s24be",
        "pcm_s32le", "pcm_s32be", "pcm_u8", "pcm_f32le", "pcm_f64le"
    };
    for (size_t i = 0; i < sizeof(decoders) / sizeof(decoders[0]); i++) {
        check_decoder(decoders[i]);
    }

    /* 3. Muxers & Forma output extension auto-detection */
    const char *muxers[] = {
        "mp4", "mov", "ipod", "matroska", "webm", "avi", "gif",
        "mp3", "wav", "flac", "ogg", "opus", "image2", "webp", "rawvideo", "null"
    };
    for (size_t i = 0; i < sizeof(muxers) / sizeof(muxers[0]); i++) {
        check_muxer(muxers[i]);
    }
    const char *output_files[] = {
        "out.jpg", "out.png", "out.webp", "out.bmp", "out.tiff", "out.gif",
        "out.mp4", "out.mkv", "out.webm", "out.mov", "out.avi",
        "out.mp3", "out.wav", "out.flac", "out.m4a", "out.ogg", "out.opus"
    };
    for (size_t i = 0; i < sizeof(output_files) / sizeof(output_files[0]); i++) {
        check_output_filename(output_files[i]);
    }

    /* 4. Demuxers (note: configure `mpegps` -> "mpeg", `image_*_pipe` -> "*_pipe") */
    const char *demuxers[] = {
        "mov", "matroska", "avi", "gif",
        "mp3", "wav", "flac", "aac", "ogg",
        "image2", "image2pipe",
        "jpeg_pipe", "png_pipe", "webp_pipe", "bmp_pipe", "tiff_pipe", "gif_pipe",
        "mjpeg", "rawvideo", "mpegts", "mpeg", "ivf", "h264", "hevc"
    };
    for (size_t i = 0; i < sizeof(demuxers) / sizeof(demuxers[0]); i++) {
        check_demuxer(demuxers[i]);
    }

    /* 5. Parsers */
    check_parser(AV_CODEC_ID_H264, "h264");
    check_parser(AV_CODEC_ID_HEVC, "hevc");
    check_parser(AV_CODEC_ID_VP8, "vp8");
    check_parser(AV_CODEC_ID_VP9, "vp9");
    check_parser(AV_CODEC_ID_AV1, "av1");
    check_parser(AV_CODEC_ID_MPEG4, "mpeg4video");
    check_parser(AV_CODEC_ID_MPEG2VIDEO, "mpegvideo");
    check_parser(AV_CODEC_ID_MJPEG, "mjpeg");
    check_parser(AV_CODEC_ID_PNG, "png");
    check_parser(AV_CODEC_ID_WEBP, "webp");
    check_parser(AV_CODEC_ID_BMP, "bmp");
    check_parser(AV_CODEC_ID_GIF, "gif");
    check_parser(AV_CODEC_ID_AAC, "aac");
    check_parser(AV_CODEC_ID_MP3, "mpegaudio");
    check_parser(AV_CODEC_ID_OPUS, "opus");
    check_parser(AV_CODEC_ID_VORBIS, "vorbis");
    check_parser(AV_CODEC_ID_FLAC, "flac");
    check_parser(AV_CODEC_ID_AC3, "ac3");

    /* 6. Bitstream filters (note: configure `dump_extradata` -> "dump_extra") */
    const char *bsfs[] = {
        "aac_adtstoasc", "h264_mp4toannexb", "hevc_mp4toannexb",
        "extract_extradata", "dump_extra",
        "vp9_superframe", "vp9_superframe_split",
        "av1_frame_split", "av1_frame_merge", "null"
    };
    for (size_t i = 0; i < sizeof(bsfs) / sizeof(bsfs[0]); i++) {
        check_bsf(bsfs[i]);
    }

    /* 6. Filters (Forma convert/video-edit + auto-inserted/plumbing filters) */
    const char *filters[] = {
        "scale", "crop", "pad", "transpose", "hflip", "vflip",
        "fps", "split", "palettegen", "paletteuse", "setpts",
        "volume", "atempo", "aresample", "format", "aformat",
        "null", "anull", "buffer", "buffersink", "abuffer", "abuffersink",
        "nullsink", "anullsink", "trim", "atrim", "asetpts", "asetnsamples", "setsar"
    };
    for (size_t i = 0; i < sizeof(filters) / sizeof(filters[0]); i++) {
        check_filter(filters[i]);
    }

    /* 7. Local file & pipe protocols */
    check_protocol("file", 0);
    check_protocol("file", 1);
    check_protocol("pipe", 0);
    check_protocol("pipe", 1);

    /* 8. Real runtime initialization of every external static library + core codecs */
    check_video_encoder_open("libx264", AV_PIX_FMT_YUV420P);
    check_video_encoder_open("libvpx-vp9", AV_PIX_FMT_YUV420P);
    check_video_encoder_open("libwebp", AV_PIX_FMT_YUV420P);
    check_video_encoder_open("png", AV_PIX_FMT_RGB24);
    check_video_encoder_open("mjpeg", AV_PIX_FMT_YUVJ420P);
    check_audio_encoder_open("libmp3lame", 44100);
    check_audio_encoder_open("libopus", 48000);
    check_audio_encoder_open("libvorbis", 44100);
    check_audio_encoder_open("aac", 48000);
    check_audio_encoder_open("flac", 48000);
    check_decoder_open("libdav1d");
    check_decoder_open("hevc");
    check_decoder_open("h264");

    /* 9. Real filtergraph parsing of Forma's actual filter pipelines */
    check_filtergraph_parse(
        "animated-gif",
        "fps=12,scale='min(480,iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=192[p];[s1][p]paletteuse");
    check_filtergraph_parse(
        "video-edit-transform",
        "transpose=1,hflip,vflip,crop='min(iw,ih)':'min(iw,ih)':'(iw-ow)/2':'(ih-oh)/2',scale='trunc(iw/2)*2':'trunc(ih/2)*2',setpts=PTS/1.5");
    check_filtergraph_parse(
        "thumbnail-rgba",
        "scale=152:86:force_original_aspect_ratio=decrease,pad=152:86:(ow-iw)/2:(oh-ih)/2:color=0x1E1E1E,format=rgba");
    check_filtergraph_parse(
        "audio-edit",
        "volume=1.50,atempo=1.5,aresample=48000");

    if (g_failures > 0) {
        fprintf(stderr, "\nSmoke test FAILED with %d error(s).\n", g_failures);
        return 1;
    }

    printf("\nAll Forma FFmpeg static library smoke checks PASSED.\n");
    return 0;
}
