Fonts for tests of right-to-left text, cut down from Noto Sans Arabic Regular
and Noto Sans Hebrew Regular (SIL Open Font License 1.1, OFL-Noto.txt):

  python3 -m fontTools.subset NotoSansArabic-Regular.ttf \
    --unicodes=20,28,29,2E,30-39,3A,2D,25,AB,BB,600-65F,660-66D,670-6D3,6D5,6F0-6F9,200C-200F,2066-2069,2026 \
    --layout-features='*' --no-hinting --name-IDs='*' \
    --output-file=NotoSansArabic-Subset.ttf
  python3 -m fontTools.subset NotoSansHebrew-Regular.ttf \
    --unicodes=20,2E,30-39,591-5F4,200C-200F \
    --layout-features='*' --no-hinting --name-IDs='*' \
    --output-file=NotoSansHebrew-Subset.ttf
