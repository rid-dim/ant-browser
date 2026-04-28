Drop platform-appropriate app icons here:

- 32x32.png
- 128x128.png
- 128x128@2x.png
- icon.png   (1024x1024 recommended)
- icon.icns  (macOS)
- icon.ico   (Windows)

Until real artwork is available, generate placeholder PNGs with ImageMagick:

  convert -size 1024x1024 xc:#1a1a1d -fill "#6c8cff" -gravity center -pointsize 600 \
          -font "DejaVu-Sans-Bold" -annotate 0 "🐜" icon.png
  convert icon.png -resize 32x32   32x32.png
  convert icon.png -resize 128x128 128x128.png

Tauri will refuse to bundle without these. `cargo run` (development mode)
works without icons in many setups, but `cargo tauri build` requires them.
