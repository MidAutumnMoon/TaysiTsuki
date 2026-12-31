function ytdl
    command yt-dlp \
        --no-playlist \
        -S "quality:res,hdr,codec:av1" \
        -f "bestvideo[height<=1080]+bestaudio/best" \
        --add-metadata \
        --embed-chapters \
        --embed-thumbnail \
        --embed-metadata \
        --embed-subs \
        --sub-langs 'all' \
        --ppa "EmbedSubtitle:-default_mode infer_no_subs" \
        --compat-options "no-live-chat" \
        --mtime \
        --output '%(fulltitle)s.%(ext)s' \
        --merge-output-format "mkv" \
        -- "$argv[1]"
end
