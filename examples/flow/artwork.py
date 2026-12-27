"""Opt-in image rendering. Credentials stay on the server and endpoints are fixed."""

import base64
import hashlib
import io
import json
import os
import urllib.request
import urllib.error

from engine import HERE, require

PROVIDERS = {
    "openrouter": ("OpenRouter", "OPENROUTER_API_KEY", "google/gemini-3.1-flash-image"),
    "gemini": ("Google Gemini", "GEMINI_API_KEY", "gemini-nano-banana-3"),
    "openai": ("OpenAI", "OPENAI_API_KEY", "gpt-image-2.6-flare"),
}
LIMIT = 12  # Attempts per local database per UTC day, including failed requests.
TASKS = {
    "portrait": "Create one original cinematic illustrated character portrait, chest up, clean backdrop. Give the lead distinctive facial features, hairstyle and a signature accessory. No other people.",
    "design": "Create a professional landscape character model sheet on warm white paper. Left: three aligned full body views (front, profile, back) in one story-appropriate outfit. Right: three large expressive face studies and a detailed accessory study. Invent new views. Keep the reference face, hair, proportions, distinctive features and drawing style exactly consistent.",
    "scene": "Illustrate a cinematic triptych of THREE distinct sequential shots, side by side, with narrow gutters. Establish the location and protagonist, show a close reaction at the story's turning point, then a decisive action. Depict the specific events and setting of the brief. Match the face and visual style of the first image and wardrobe of the second throughout. No model sheet.",
}


def setting(name, default=""):
    if name in os.environ:
        return os.environ[name].strip()
    path = HERE.parents[1] / ".env"
    if path.is_file():
        for line in path.read_text().splitlines():
            if line.startswith(name + "="):
                return line.split("=", 1)[1].strip().strip("'\"")
    return default


def provider_info(provider):
    require(
        isinstance(provider, str) and provider in PROVIDERS, "Unknown image provider"
    )
    return PROVIDERS[provider]


def key(provider):
    _, name, _ = provider_info(provider)
    token = setting(name)
    require(token, f"Set {name} in the environment or project .env.")
    return token


def allowance(engine, provider, day):
    title, variable, model = provider_info(provider)
    name = f"AXIOM_{provider.upper()}_DAILY_LIMIT"
    value = setting(name, str(LIMIT))
    require(
        value.isascii() and value.isdigit() and len(value) <= 6,
        f"Invalid {name}. Use a nonnegative integer up to 999999.",
    )
    used, extra = engine.db.execute(
        """SELECT count(*),coalesce((SELECT extra FROM image_allowance
        WHERE day=? AND provider=?),0) FROM image_calls WHERE day=? AND provider=?""",
        (day, provider, day, provider),
    ).fetchone()
    cap = int(value) + extra if int(value) else 0
    return dict(
        id=provider,
        title=title,
        variable=variable,
        model=model,
        configured=bool(setting(variable)),
        limit=cap,
        remaining=max(0, cap - used),
        used=used,
        day=day,
    )


def options(engine):
    day = engine.db.execute("SELECT date('now')").fetchone()[0]
    return [allowance(engine, provider, day) for provider in PROVIDERS]


def extend(engine, request):
    provider = request.get("provider")
    with engine.db:
        engine.db.execute("BEGIN IMMEDIATE")
        day = engine.db.execute("SELECT date('now')").fetchone()[0]
        info = allowance(engine, provider, day)
        require(
            info["configured"]
            and info["limit"] > 0
            and not info["remaining"]
            and request.get("day") == day
            and request.get("limit") == info["limit"],
            "Allowance changed. Refresh before extending it.",
        )
        engine.db.execute(
            """INSERT INTO image_allowance VALUES(?,?,3)
            ON CONFLICT(day,provider) DO UPDATE SET extra=extra+3""",
            (day, provider),
        )
        return options(engine)


def encode(data):
    return base64.b64encode(data).decode("ascii")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def normalize(raw, portrait):
    from PIL import Image, ImageOps

    try:
        with Image.open(io.BytesIO(raw), formats=["JPEG", "PNG", "WEBP"]) as source:
            require(
                128 <= min(source.size) and max(source.size) <= 4096,
                "Unexpected image dimensions",
            )
            image = ImageOps.exif_transpose(source).convert("RGB")
            edge = 1280 if portrait else 2400
            image.thumbnail((edge, edge))
            for quality in (94, 85, 70, 50):
                out = io.BytesIO()
                image.save(out, "JPEG", quality=quality)
                if out.tell() <= (768 if portrait else 3072) * 1024:
                    return out.getvalue()
    except (OSError, Image.DecompressionBombError) as exc:
        raise ValueError("Image provider returned unreadable artwork") from exc
    raise ValueError("Rendered image exceeds the storage limit")


def request_image(token, stage, brief, references, provider):
    prompt = f"{TASKS[stage]} No captions, labels, typography or watermarks. Character and story: {brief['name']}. {brief['story']}"
    if stage != "portrait":
        prompt += " Accent color: " + ["orange", "teal", "violet", "red"][brief["suit"]]
        prompt += (
            ". Emotional emphasis: "
            + ["curiosity", "determination", "delight"][brief["mood"]]
        )
    title, _, model = provider_info(provider)
    portrait = stage == "portrait"
    ratio = "3:4" if portrait else "16:9"
    headers = {"Content-Type": "application/json"}
    if provider == "gemini":
        endpoint = "https://generativelanguage.googleapis.com/v1beta/interactions"
        headers.update({"x-goog-api-key": token, "Api-Revision": "2026-05-20"})
        parts = [dict(type="text", text=prompt)]
        parts.extend(
            dict(type="image", mime_type="image/jpeg", data=encode(data))
            for data in references
        )
        payload = dict(
            model=model,
            input=parts,
            store=False,
            response_format=dict(
                type="image",
                mime_type="image/jpeg",
                aspect_ratio=ratio,
                image_size="1K",
            ),
        )
    else:
        headers["Authorization"] = "Bearer " + token
        urls = ["data:image/jpeg;base64," + encode(data) for data in references]
        if provider == "openai":
            endpoint = "https://api.openai.com/v1/images/" + (
                "edits" if urls else "generations"
            )
            payload = dict(
                model=model,
                prompt=prompt,
                size="1024x1536" if portrait else "1536x1024",
                n=1,
            )
            if urls:
                payload["images"] = [dict(image_url=url) for url in urls]
        else:
            endpoint = "https://openrouter.ai/api/v1/chat/completions"
            content = [dict(type="text", text=prompt)]
            content.extend(
                dict(type="image_url", image_url=dict(url=url)) for url in urls
            )
            payload = dict(
                model=model,
                messages=[dict(role="user", content=content)],
                modalities=["image", "text"],
                image_config=dict(aspect_ratio=ratio, image_size="1K"),
            )
    req = urllib.request.Request(
        endpoint, data=json.dumps(payload).encode(), headers=headers
    )
    try:
        with urllib.request.urlopen(req, timeout=150) as response:
            result = json.loads(response.read(16000000))
        if provider == "gemini":
            encoded = next(
                part["data"]
                for step in result["steps"]
                if step["type"] == "model_output"
                for part in step["content"]
                if part["type"] == "image"
            )
        elif provider == "openai":
            encoded = result["data"][0]["b64_json"]
        else:
            url = result["choices"][0]["message"]["images"][0]["image_url"]["url"]
            require(
                isinstance(url, str) and url.startswith("data:image/"),
                "Missing image data",
            )
            encoded = url.split(",", 1)[1]
        raw = base64.b64decode(encoded, validate=True)
    except urllib.error.HTTPError as exc:
        raise ValueError(
            f"{title} returned HTTP {exc.code}. Check the key, credits and model access."
        ) from exc
    except OSError as exc:
        raise ValueError(
            f"Could not reach {title}. Check connectivity before retrying."
        ) from exc
    except (KeyError, TypeError, IndexError, ValueError, StopIteration) as exc:
        raise ValueError(
            f"{title} returned no usable image. Review your brief before retrying."
        ) from exc
    require(raw not in references, "Provider repeated a reference image")
    data = normalize(raw, stage == "portrait")
    require(data not in references, "Provider repeated a reference image")
    return data


def generate(engine, stage, brief, refs, consent, provider="openrouter"):
    require(consent is True, "Confirm the paid image request")
    token = key(provider)
    from importlib.util import find_spec

    require(find_spec("PIL") is not None, "Install Pillow to enable image generation")
    with engine.db:
        engine.db.execute("BEGIN IMMEDIATE")
        day = engine.db.execute("SELECT date('now')").fetchone()[0]
        info = allowance(engine, provider, day)
        require(
            engine.ask("render", info["remaining"], consent) == ["Attempt"],
            f"Local daily limit reached for {info['title']}. Extend today's allowance or switch providers.",
        )
        engine.db.execute(
            "INSERT INTO image_calls(day,provider) VALUES(?,?)", (day, provider)
        )
    return request_image(token, stage, brief, refs, provider)
