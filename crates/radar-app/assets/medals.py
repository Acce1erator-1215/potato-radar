"""Draws a medal of the podium in the style of the ones there and cuts it out: medals/<award>.png, 240 x 240, transparent.

  python medals.py ready <award> <dir>      the references and the prompt with SCENES[<award>]
  codex exec --skip-git-repo-check -s workspace-write -C <dir> -i <dir>/ref-best.png -i <dir>/ref-turn.png -i <dir>/ref-sudden.png - < <dir>/prompt.txt
  python medals.py cut <dir>/out.png <award>  that picture -> medals/<award>.png

The middle line is for Git Bash and takes 2-10 minutes. Look at the picture before cutting it. A new award needs its scene
in SCENES and its line in MEDALS (src/flags.rs). No purple or pink field: it is too near the magenta ground and gets holes,
which `cut` refuses. Needs numpy, Pillow and codex signed in."""
import sys
from pathlib import Path

import numpy as np
from PIL import Image

MEDALS = Path(__file__).parent / "medals"
MAGENTA = (255, 0, 255)
# what the drawings are to look like
REFS = ("best", "turn", "sudden")
# one joke each, big enough to read at 90 pixels
SCENES = {
    "behind": (
        "a puppet theatre: heavy dark-red velvet curtains hang at the left and right edge, plain navy backdrop. In the "
        "upper half a big anthropomorphic grey-steel battleship leans out over the top of the little stage from behind "
        "the curtain with a sly, smug, half-lidded grin; its two muscular grey arms hold wooden cross-shaped puppet "
        "controls. From the controls a few thick strings run down to a TINY warship puppet on the stage below, which "
        "wears a golden crown, has a silly blank proud face with wooden puppet cheeks, and takes a bow in a round yellow "
        "spotlight. The joke: the star of the show is only a puppet, the big one behind the curtain does all the work. "
        "Big size difference. "
    ),
    "ddspot": (
        "dark navy night field. On the left a big anthropomorphic grey-steel battleship leans forward with two ENORMOUS "
        "bulging round eyes that pop far out of its superstructure on stalks, like a cartoon take; each eye is a glowing "
        "searchlight and shoots a broad bright yellow light beam to the lower right. Caught in the beams, at the lower "
        "right, a TINY slim grey destroyer with little legs freezes in the middle of tiptoeing away, holding a small "
        "leafy green twig in each hand as a useless disguise, terrified face, big drops of sweat. The battleship has a "
        "gleeful wide grin. The joke: nobody can hide from these eyes. No binoculars, no telescope. "
    ),
    "defend": (
        "deep teal field with a few bold lighter teal rays. A big bulky anthropomorphic grey-steel battleship sits with "
        "its whole weight on a small bright-yellow sandy islet that is far too small for it, arms crossed over its hull, "
        "eyebrows down, lower lip stuck out: the most stubborn sulking face imaginable, it will not move an inch. From "
        "the lower right a small bright-orange-red cartoon warship, about one third as long as the battleship and large "
        "enough to read clearly, pushes against its belly with both hands and all its strength, eyes squeezed shut, teeth "
        "clenched, sweat drops flying, and achieves nothing. Dark-blue waves with white foam around the islet. No fence, "
        "no other objects. The joke: the stubborn homeowner who refuses to leave. "
    ),
    "cap": (
        "deep teal field with dark-blue waves and white foam at the bottom. A big anthropomorphic grey-steel battleship "
        "with a greedy, overjoyed, tongue-out grin sprints to the right on short cartoon legs over the waves. Under its "
        "left arm it clutches a fat bundle of plain blank flags in red, yellow and white which it has already grabbed, "
        "some falling out behind it; with its raised right arm it rams one big plain blank red flag on a golden pole into "
        "a tiny sandy islet in front of it. Little speed lines behind it. The joke: a greedy flag hoarder who claims "
        "every spot on the sea. All flags are completely plain, with no emblem, star or writing. "
    ),
    "dd": (
        "deep forest-green field with a few bold lighter green rays. A big anthropomorphic grey-steel battleship fills "
        "the left two thirds; it wears a brown explorer's safari hat and has a smug toothy hunter's grin with one raised "
        "eyebrow. With one muscular grey arm it holds up, right in the CENTRE-RIGHT of the field and close to its own "
        "face, a small slim light-grey destroyer by the scruff between two fingers, like a caught kitten. The destroyer "
        "is about one third as long as the battleship, large enough to read clearly, complete and not touching the "
        "wreath: big white panicked eyes, open mouth, little legs kicking, two big blue tears flying off. In its other "
        "hand the battleship holds a butterfly net with a plain white mesh. Dark-blue waves with white foam at the "
        "bottom. No purple anywhere. "
    ),
    "sail": (
        "bright teal-blue sky field with one or two simple white clouds, dark-blue waves with white foam at the bottom. A "
        "big bulky anthropomorphic grey-steel battleship sits squeezed into a ridiculously small brown wooden rowing boat "
        "which almost sinks under it, and rows with two huge wooden oars held in muscular grey arms, water splashing from "
        "the blades. It wears a wide yellow straw hat and has a blissful carefree holiday smile, eyes closed, cheeks "
        "puffed as if it whistles. A plump white seagull sleeps on its main gun barrel, from which hang a few cobwebs. "
        "The joke: a warship on a rowing trip. No sails, no sailing boat. "
    ),
    "underdog": (
        "deep purple field with bold golden rays bursting from the centre. In the lower left foreground a tiny but fierce "
        "anthropomorphic grey-steel warship (small hull, a small bridge with determined angry eyes and clenched teeth, "
        "one muscular grey arm, one mini gun turret) stands on dark-blue waves with white foam and lands a huge uppercut. "
        "In the upper right a gigantic grey-steel battleship, at least three times as big, is being knocked flying and "
        "tilted backwards by the punch, with a terrified face, wide eyes, open mouth, drops of sweat, and a golden crown "
        "slipping off crooked on its top. A big yellow-and-white comic impact star where the fist meets the giant's hull, "
        "a few small star sparks. The size difference between the tiny winner and the huge loser is the joke and must be "
        "obvious. "
    ),
    "top_fail": (
        "dark blue-grey field, plain and calm. One big bulky anthropomorphic grey-steel battleship lounges lazily on its "
        "back in an orange-and-white striped life ring floating on a flat calm sea, fast asleep: eyes closed, mouth "
        "slack, one big round snot bubble at its nose, arms dangling over the ring. An oversized golden crown has slipped "
        "down and covers one of its eyes. Its main gun barrels droop limply downwards like wet noodles. Two or three "
        "EMPTY round sleep bubbles float up beside its head (plain blank bubbles, never the letter Z or any other "
        "letter). Mood: a king who naps through the whole battle. "
    ),
}
PROMPT = """Use your image_generation tool to create ONE image, a new medal of the same set as the three attached reference medals. Pass the reference images to the tool so that the style and frame match them.

FRAME (identical to the references, same proportions and position): a gold clasp bar on top with a short ribbon of vertical navy / white / red / white / navy stripes, a gold scrollwork hanger, a round wreath of embossed gold laurel leaves with thick black outlines, a gold fleur-de-lis scroll ornament at the bottom centre. Same thick black outlines, same cel-shaded American comic / sticker rendering, same gold shading, same grey-steel battleship character design with a face on its superstructure.

INSIDE THE ROUND FIELD: {scene}

HARD RULES: exactly one medal, centred, complete and filling about 85 % of the height of a square 1024x1024 canvas. The whole background outside the medal is one flat pure magenta #FF00FF, no gradient, no shadow, no glow, no floor. No magenta, pink or purple anywhere inside the medal. Everything of the scene stays inside the wreath. No text, letters, digits, flags with writing, hull numbers, signatures or watermarks anywhere. The scene must read clearly when shrunk to 90 pixels: few, big, bold shapes.

You MUST call the image_generation tool; do not draw it with a script. Save the PNG as out.png in the current working directory and reply with only that file name."""


def ready(award, folder):
    for ref in REFS:
        medal = Image.open(MEDALS / f"{ref}.png").convert("RGBA").resize((480, 480), Image.LANCZOS)
        ground = Image.new("RGBA", (512, 512), MAGENTA + (255,))
        ground.alpha_composite(medal, (16, 16))
        ground.convert("RGB").save(Path(folder) / f"ref-{ref}.png")
    (Path(folder) / "prompt.txt").write_text(PROMPT.format(scene=SCENES[award]), "utf-8")


def cut(picture, award):
    a = np.asarray(Image.open(picture).convert("RGB")).astype(float)
    ground = np.median(np.concatenate([a[:12].reshape(-1, 3), a[-12:].reshape(-1, 3)]), axis=0)
    # clear within 60 of the ground, solid from 170 on, the ground's colour taken out in between
    alpha = np.clip((np.sqrt(((a - ground) ** 2).sum(2)) - 60) / 110, 0, 1)[..., None]
    colour = np.where(alpha > 0, (a - ground * (1 - alpha)) / np.maximum(alpha, 0.05), 0)
    medal = Image.fromarray(np.dstack([np.clip(colour, 0, 255), alpha * 255]).astype("uint8"))
    medal = medal.crop(medal.getchannel("A").point(lambda v: 255 if v > 90 else 0).getbbox())
    solid = np.asarray(medal.getchannel("A"))
    h, w = solid.shape
    y, x = np.mgrid[:h, :w]
    holes = int((solid[(x - w / 2) ** 2 + (y - h * 0.57) ** 2 < (w * 0.36) ** 2] < 250).sum())
    if holes > 100:
        sys.exit(f"{award}: {holes} see-through pixels in the field, its colour is too near the ground; draw it again")
    side = max(medal.size)
    square = Image.new("RGBA", (side, side))
    square.paste(medal, ((side - w) // 2, (side - h) // 2))
    small = square.resize((240, 240), Image.LANCZOS)
    small.quantize(255, method=Image.Quantize.FASTOCTREE, dither=Image.Dither.FLOYDSTEINBERG).save(MEDALS / f"{award}.png", optimize=True)
    print(award, medal.size, holes, "see-through")


if __name__ == "__main__":
    {"ready": ready, "cut": cut}[sys.argv[1]](*sys.argv[2:])
