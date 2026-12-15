"""Visualizador público do OneDrive. Executado com o link pela entrada padrão."""
import json
import shutil
import sys
from urllib.parse import urlsplit

try:
    from playwright.sync_api import Error, TimeoutError, sync_playwright
except ImportError:
    sys.exit(3)


def launch(chromium):
    for channel in ("msedge", "chrome", None):
        try:
            return chromium.launch(channel=channel, chromium_sandbox=True)
        except Error:
            pass
    sys.exit(3)


def allowed(route):
    url = urlsplit(route.request.url)
    host = url.hostname or ""
    if (url.scheme == "https" and not url.username and not url.password
            and url.port in (None, 443)
            and (host in ("1drv.ms", "photos.onedrive.com", "onedrive.live.com")
                 or host.endswith((".microsoftpersonalcontent.com", ".cdn.office.net",
                                   ".static.microsoft", ".1drv.com", ".svc.ms")))):
        return route.continue_()
    return route.abort()


def original(page, link, output):
    # Ler só o tipo e o tamanho publicados pelo visualizador, sem copiar URLs temporárias.
    items = set()

    def metadata(response):
        if (response.status != 200
                or not (urlsplit(response.url).hostname or "").endswith(".microsoftpersonalcontent.com")
                or "application/json" not in response.headers.get("content-type", "")):
            return
        try:
            item = response.json()
        except (Error, ValueError):
            return
        if isinstance(item, dict) and isinstance(item.get("file"), dict):
            mime, size = item["file"].get("mimeType"), item.get("size")
            if mime in ("image/png", "image/jpeg", "video/mp4") and isinstance(size, int):
                items.add((mime, size))

    page.on("response", metadata)
    view = page.goto(link, wait_until="domcontentloaded", timeout=35000)
    if not view:
        sys.exit(6)
    if view.status == 401 or urlsplit(page.url).hostname in ("login.live.com", "login.microsoftonline.com"):
        sys.exit(4)
    if view.status == 429:
        sys.exit(8)
    if view.status >= 500:
        sys.exit(7)
    if view.status != 200 or urlsplit(page.url).hostname != "onedrive.live.com":
        sys.exit(6)
    button = page.locator('button[aria-label="Download"]')
    try:
        button.wait_for(timeout=20000)
    except TimeoutError:
        if page.get_by_text("You need permission", exact=True).count():
            sys.exit(4)
        sys.exit(6)
    if not button.is_enabled() or len(items) != 1:
        sys.exit(6)
    mime, size = items.pop()
    if output:
        with page.expect_download(timeout=45000) as event:
            button.click(timeout=10000)
        download = event.value
        origin = urlsplit(download.url)
        if origin.scheme != "https" or not (
            (origin.hostname == "onedrive.live.com" and origin.path.endswith("/_layouts/15/download.aspx"))
            or (origin.hostname or "").endswith(".files.1drv.com")
        ):
            sys.exit(6)
        source = download.path()
        if source.stat().st_size != size:
            sys.exit(9)
        with source.open("rb") as src, open(output, "xb") as dest:
            shutil.copyfileobj(src, dest)
    return mime, size


def run():
    link, output = json.load(sys.stdin)
    with sync_playwright() as pw:
        browser = launch(pw.chromium)
        try:
            ctx = browser.new_context(locale="en-US", accept_downloads=bool(output),
                                      service_workers="block")
            ctx.route("**/*", allowed)
            try:
                return original(ctx.new_page(), link, output)
            finally:
                ctx.close()
        finally:
            browser.close()


try:
    print(json.dumps(run()))
except TimeoutError:
    sys.exit(7)
except Exception:
    # Os detalhes do driver podem conter o link de compartilhamento.
    sys.exit(6)
