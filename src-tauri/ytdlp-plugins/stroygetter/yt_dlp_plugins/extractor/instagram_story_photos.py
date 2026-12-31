"""yt-dlp drops the photos of a story: it only keeps items that have a video format.

This gives photos one image format, named "photo", so that they are kept.
Written to disk and loaded by src/commands/instagram.rs (story links only).
"""
from yt_dlp.extractor.instagram import InstagramStoryIE


class StroyGetterStoryIE(InstagramStoryIE, plugin_name='stroygetter'):
    def _extract_product(self, *args, **kwargs):
        info = super()._extract_product(*args, **kwargs)
        images = info.get('thumbnails')
        if not info.get('formats') and images:
            largest = max(images, key=lambda image: image.get('width') or 0)
            info['formats'] = [{
                'format_id': 'photo',
                'url': largest['url'],
                'ext': 'jpg',
                'vcodec': 'none',
                'acodec': 'none',
            }]
        return info
