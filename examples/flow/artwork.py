"""Opt-in image rendering. Only this adapter talks to OpenRouter."""

import base64
import hashlib
import io
import json
import os
import urllib.request
import urllib.error

from engine import HERE, require

MODEL = "google/gemini-3.1-flash-image"
LIMIT = 12  # Attempts per local database per UTC day, including failed requests.
TASKS = {
    "portrait": "Create one original cinematic illustrated character portrait, chest up, clean backdrop. Give the lead distinctive facial features, hairstyle and a signature accessory. No other people.",
    "design": "Create a professional landscape character model sheet on warm white paper. Left: three aligned full body views (front, profile, back) in one story-appropriate outfit. Right: three large expressive face studies and a detailed accessory study. Invent new views. Keep the reference face, hair, proportions, distinctive features and drawing style exactly consistent.",
    "scene": "Illustrate a cinematic triptych of THREE distinct sequential shots, side by side, with narrow gutters. Establish the location and protagonist, show a close reaction at the story's turning point, then a decisive action. Depict the specific events and setting of the brief. Match the face and visual style of the first image and wardrobe of the second throughout. No model sheet.",
}


def key():
    if os.environ.get("OPENROUTER_API_KEY"):
        return os.environ["OPENROUTER_API_KEY"]
    path = HERE.parents[1] / ".env"
    if path.is_file():
        for line in path.read_text().splitlines():
            if line.startswith("OPENROUTER_API_KEY="):
                return line.split("=", 1)[1].strip().strip("'\"")
    raise ValueError("Set OPENROUTER_API_KEY in the environment or project .env.")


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


def request_image(token, stage, brief, references):
    prompt = f"{TASKS[stage]} No captions, labels, typography or watermarks. Character and story: {brief['name']}. {brief['story']}"
    if stage != "portrait":
        prompt += " Accent color: " + ["orange", "teal", "violet", "red"][brief["suit"]]
        prompt += (
            ". Emotional emphasis: "
            + ["curiosity", "determination", "delight"][brief["mood"]]
        )
    content = [{"type": "text", "text": prompt}]
    for data in references:
        content.append(
            {
                "type": "image_url",
                "image_url": {"url": "data:image/jpeg;base64," + encode(data)},
            }
        )
    payload = dict(
        model=MODEL,
        messages=[dict(role="user", content=content)],
        modalities=["image", "text"],
        image_config={
            "aspect_ratio": "3:4" if stage == "portrait" else "16:9",
            "image_size": "1K",
        },
    )
    req = urllib.request.Request(
        "https://openrouter.ai/api/v1/chat/completions",
        data=json.dumps(payload).encode(),
        headers={
            "Authorization": "Bearer " + token,
            "Content-Type": "application/json",
        },
    )
    try:
        with urllib.request.urlopen(req, timeout=150) as response:
            result = json.loads(response.read(16000000))
        url = result["choices"][0]["message"]["images"][0]["image_url"]["url"]
        require(
            isinstance(url, str) and url.startswith("data:image/"), "Missing image data"
        )
        raw = base64.b64decode(url.split(",", 1)[1], validate=True)
    except urllib.error.HTTPError as exc:
        raise ValueError(
            f"OpenRouter returned HTTP {exc.code}. Check the key, credits and model access."
        ) from exc
    except OSError as exc:
        raise ValueError(
            "Could not reach OpenRouter. Check connectivity before retrying."
        ) from exc
    except (KeyError, TypeError, IndexError, ValueError) as exc:
        raise ValueError(
            "OpenRouter returned no usable image. Review your brief before retrying."
        ) from exc
    require(raw not in references, "Provider repeated a reference image")
    data = normalize(raw, stage == "portrait")
    require(data not in references, "Provider repeated a reference image")
    return data


def generate(engine, stage, brief, refs, consent):
    require(consent is True, "Confirm the paid OpenRouter request")
    token = key()
    from importlib.util import find_spec

    require(find_spec("PIL") is not None, "Install Pillow to enable image generation")
    with engine.db:
        engine.db.execute("BEGIN IMMEDIATE")
        used = engine.db.execute(
            "SELECT count(*) FROM image_calls WHERE day=date('now')"
        ).fetchone()[0]
        require(
            engine.ask("render", max(0, LIMIT - used), consent) == ["Attempt"],
            "Daily image request limit reached",
        )
        engine.db.execute("INSERT INTO image_calls(day) VALUES(date('now'))")
    return request_image(token, stage, brief, refs)
