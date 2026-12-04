#!/usr/bin/env python3
"""
Build Polarity Smart Search Golden Evaluation Benchmark (`eval_queries.jsonl`).

350 queries spanning 10 hard archetypes (35 each), independently proposed and
cross-graded (0-3) by TWO independent LLM judges so v2 never grades its own
homework:
  1. Vertex AI Express (`gemini-3.8-flash`)
  2. SubQ Savant 1.4 (`subq-savant-1.4`, reasoning_effort="low", temperature=1,
     strict json_schema, chunk_size <= 5)

Every candidate title is resolved against real catalog metadata (`polar-search-v1.bin`
and optional `catalog_v2.jsonl`) so no hallucinated IMDb IDs enter `qrels`.
Unresolved 2024-2026 / tail titles are also kept in `qrels_by_title` so v2's
expanded 40k catalog receives fair credit.

SECURITY: API keys are read strictly from local secret files and NEVER printed,
logged, or written into any output file.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import math
import os
import re
import struct
import sys
import tempfile
import threading
import time
import unicodedata
import urllib.error
import urllib.request
import zlib
from collections import Counter, defaultdict
from pathlib import Path
from typing import Any, Dict, List, Optional, Tuple

DEFAULT_V1_INDEX = Path(os.environ.get("LOCALAPPDATA", "")) / "app.getpolar.desktop" / "polar-search-v1.bin"

VERTEX_ENDPOINT_TMPL = "https://aiplatform.googleapis.com/v1/publishers/google/models/{model}:generateContent"
SUBQ_ENDPOINT = "https://api.subq.ai/v1/chat/completions"

# Conservative cost estimates ($ per 1M tokens) for live budget safety cap
VERTEX_IN_COST_PER_M = 0.50
VERTEX_OUT_COST_PER_M = 3.00
SUBQ_IN_COST_PER_M = 2.00
SUBQ_OUT_COST_PER_M = 8.00

ARCHETYPES = [
    "exact_colliding",
    "typos_nearmiss",
    "plot_memory",
    "relational_analogy",
    "entity_vibe",
    "compositional_negation",
    "multi_constraint",
    "idioms_tropes",
    "non_english_acronyms",
    "recent_tail",
]

CANONICAL_GENRES = [
    "Action", "Adventure", "Animation", "Comedy", "Crime", "Documentary",
    "Drama", "Family", "Fantasy", "History", "Horror", "Music", "Mystery",
    "Romance", "Sci-Fi", "Thriller", "War", "Western",
]

# ---------------------------------------------------------------------------
# 350 Golden Queries (35 per archetype x 10 archetypes)
# ---------------------------------------------------------------------------


def _q(
    query: str,
    archetype: str,
    *,
    expect_non_title: bool = True,
    expected_intent: str = "semantic",
    forbidden_tones: Optional[List[str]] = None,
    forbidden_genres: Optional[List[str]] = None,
    forbidden_keywords: Optional[List[str]] = None,
    hard_constraints: Optional[Dict[str, Any]] = None,
    notes: str = "",
) -> Dict[str, Any]:
    return {
        "query": query,
        "archetype": archetype,
        "expect_non_title": expect_non_title,
        "expected_intent": expected_intent,
        "forbidden_tones": forbidden_tones or [],
        "forbidden_genres": forbidden_genres or [],
        "forbidden_keywords": forbidden_keywords or [],
        "hard_constraints": hard_constraints or {},
        "notes": notes,
    }


def build_seed_queries() -> List[Dict[str, Any]]:
    seeds: List[Dict[str, Any]] = []

    # 1. Exact & colliding titles (35)
    exact_list = [
        ("Dune", "colliding 2021/2024/1984"),
        ("The Office", "colliding US/UK series"),
        ("Spider-Man", "hyphenated colliding franchise"),
        ("Amélie", "diacritic French title"),
        ("Les Misérables", "diacritic colliding adaptations"),
        ("Oldboy", "anti-regex 'old' + colliding 2003/2013"),
        ("No Country for Old Men", "anti-regex 'no'/'old'"),
        ("Little Women", "colliding 2019/1994/1933"),
        ("The Batman", "exact modern title"),
        ("The Godfather", "canonical classic"),
        ("Parasite", "colliding 2019 Korean masterpiece"),
        ("Monster", "colliding 2003/2023/anime/series"),
        ("Crash", "colliding 2004/1996"),
        ("Drive", "colliding 2011 film"),
        ("Heat", "colliding 1995 film"),
        ("Her", "short exact title"),
        ("Dark", "short title matching tone word"),
        ("Succession", "prestige series"),
        ("Severance", "modern sci-fi series"),
        ("Arcane", "animated series"),
        ("The Bear", "modern series"),
        ("WALL-E", "hyphenated animated film"),
        ("Spirited Away", "anime film"),
        ("The Mummy", "colliding 1999/1932/2017"),
        ("Titanic", "colliding 1997 classic"),
        ("Pinocchio", "colliding 1940/2022"),
        ("Mother", "colliding Bong Joon-ho 2009 / Aronofsky 2017"),
        ("Life", "colliding 2017/2007/1999"),
        ("The Count of Monte Cristo", "colliding 2002/2024"),
        ("A Star Is Born", "colliding 2018/1954/1937"),
        ("Beauty and the Beast", "colliding 1991/2017/1946"),
        ("Schindler's List", "possessive apostrophe"),
        ("New Girl", "anti-regex 'new'"),
        ("Goodfellas", "single-word classic"),
        ("The Matrix", "canonical sci-fi"),
    ]
    for title, note in exact_list:
        seeds.append(_q(title, "exact_colliding", expect_non_title=False, expected_intent="exact_title", notes=note))

    # 2. Typos & dictionary near-misses (35: 18 typos + 17 topical near-misses)
    typos = [
        ("atark on titan", "Attack on Titan"),
        ("spriited away", "Spirited Away"),
        ("interstelar", "Interstellar"),
        ("shawshnk redemtion", "The Shawshank Redemption"),
        ("breking bad", "Breaking Bad"),
        ("inceptoin", "Inception"),
        ("the godfater", "The Godfather"),
        ("strangr things", "Stranger Things"),
        ("lord of the rigns", "The Lord of the Rings"),
        ("eternal sunshien", "Eternal Sunshine of the Spotless Mind"),
        ("jurasic park", "Jurassic Park"),
        ("pulp fictin", "Pulp Fiction"),
        ("blade runer", "Blade Runner"),
        ("peky blinders", "Peaky Blinders"),
        ("fullmetal alchmist", "Fullmetal Alchemist: Brotherhood"),
        ("schindlrs list", "Schindler's List"),
        ("inglorious basterds", "Inglourious Basterds"),
        ("better cal saul", "Better Call Saul"),
    ]
    for q_text, target in typos:
        seeds.append(_q(q_text, "typos_nearmiss", expect_non_title=False, expected_intent="fuzzy_title", notes=f"typo for {target}"))

    near_misses = [
        ("cooking", "topical near-miss to 'Looking'"),
        ("heists", "topical near-miss to 'Heist'"),
        ("boxing", "topical sport query"),
        ("chess", "topical game query"),
        ("zombies", "topical monster query"),
        ("vampires", "topical near-miss to 'Vampires'"),
        ("pirates", "topical near-miss to 'Pirates'"),
        ("samurai", "topical genre query"),
        ("cyberpunk", "topical subgenre query"),
        ("surfing", "topical sport query"),
        ("detectives", "topical mystery query"),
        ("submarines", "topical near-miss to 'Submarine'"),
        ("time travel", "topical sci-fi query"),
        ("courtroom drama", "topical legal query"),
        ("prison escape", "topical thriller query"),
        ("space exploration", "topical sci-fi query"),
        ("serial killers", "topical crime query"),
    ]
    for q_text, note in near_misses:
        seeds.append(_q(q_text, "typos_nearmiss", expect_non_title=True, expected_intent="semantic", notes=note))

    # 3. Tip-of-the-tongue plot memories (35)
    plots = [
        "man trapped on mars growing potatoes to survive",
        "poor korean family infiltrates a rich household as tutors and drivers",
        "kid left home alone at christmas sets booby traps for burglars",
        "high school chemistry teacher with cancer starts cooking meth",
        "man loses short term memory every few minutes and uses tattoos to find his wife's killer",
        "soldier relives the same day of an alien invasion every time he dies",
        "dream thieves plant an idea inside a CEO's mind through layered dreams",
        "two detectives investigate occult ritual murders in louisiana across decades",
        "woman travels across the multiverse to save her daughter and her laundromat",
        "man unknowingly lives his entire life inside a giant tv studio dome",
        "banker wrongly imprisoned tunnels through his cell wall behind a poster",
        "girl trapped in a spirit bathhouse must work to free her parents turned into pigs",
        "teenager builds a time machine in a car and accidentally stops his parents from meeting",
        "boy finds a notebook that kills anyone whose name is written inside it",
        "linguist tries to communicate with giant squid aliens whose language changes how she perceives time",
        "old man ties thousands of balloons to his house to fly to south america",
        "office workers undergo surgery so their work memories and home memories are completely separate",
        "astronaut travels through a wormhole near saturn to find a new planet while his daughter ages on earth",
        "couple erases memories of each other after a painful breakup",
        "rat in paris secretly controls a clumsy chef by pulling his hair",
        "group of kids in the 1980s search for their missing friend and discover an upside down dimension",
        "debt ridden people play deadly children's games on a secret island for a cash prize",
        "new jersey mafia boss goes to therapy for panic attacks",
        "two brothers lose their bodies trying to resurrect their mother with alchemy",
        "retired hitman seeks bloody revenge after gangsters kill his puppy",
        "young jazz drummer pushed to the breaking point by an abusive conservatory teacher",
        "man wakes up in a hotel room after being locked away for fifteen years with no explanation",
        "robot left alone cleaning trash on abandoned earth falls in love with a sleek probe",
        "humanity hides behind giant walls from towering man eating giants",
        "man wakes up every morning to the exact same snowy day in pennsylvania",
        "musician travels to the land of the dead on dia de los muertos to uncover family secret",
        "chess prodigy orphan girl struggles with addiction while rising to grandmaster in the 1960s",
        "pianist and aspiring actress fall in love in los angeles while chasing their dreams",
        "black photographer visits his white girlfriend's eerie family estate for the weekend",
        "survivor of a shipwreck shares a lifeboat across the pacific ocean with a bengal tiger",
    ]
    for p in plots:
        seeds.append(_q(p, "plot_memory", expect_non_title=True, expected_intent="semantic"))

    # 4. Relational analogies (35)
    analogies = [
        "like inception but funnier",
        "like studio ghibli but darker",
        "like breaking bad but comedy",
        "like the office but in a hospital",
        "like knives out but scarier",
        "like blade runner but anime",
        "like succession but set in medieval times",
        "like stranger things but for adults",
        "like mad max but on water",
        "like parasite but american",
        "like interstellar but more emotional",
        "like john wick but with a female lead",
        "like groundhog day but sci fi action",
        "like the godfather but korean",
        "like squid game but anime",
        "like gone girl but a tv series",
        "like get out but funnier",
        "like game of thrones but in space",
        "like black mirror but hopeful",
        "like the sopranos but british",
        "like spirited away but live action",
        "like sherlock but cozy",
        "like death note but live action thriller",
        "like ted lasso but about cooking",
        "like her but darker",
        "like die hard but on a train",
        "like superbad but with girls",
        "like attack on titan but cyberpunk",
        "like the martian but underwater",
        "like dune but anime",
        "like severance but a movie",
        "like the truman show but horror",
        "like whiplash but about ballet",
        "like ocean's eleven but anime",
        "like dark but easier to follow",
    ]
    for a in analogies:
        seeds.append(_q(a, "relational_analogy", expect_non_title=True, expected_intent="pivot"))

    # 5. Entity + vibe/constraint (35)
    entity_vibes = [
        "a24 slow burn horror",
        "leonardo dicaprio thriller",
        "mappa dark anime",
        "christopher nolan sci fi",
        "denis villeneuve atmospheric sci fi",
        "hayao miyazaki cozy fantasy",
        "quentin tarantino dialogue crime",
        "bong joon ho dark satire",
        "hbo prestige crime drama",
        "pixar tearjerker",
        "willem dafoe psychological horror",
        "pedro pascal sci fi series",
        "greta gerwig coming of age",
        "park chan wook revenge thriller",
        "kyoto animation slice of life",
        "martin scorsese gangster movie",
        "wes anderson whimsical comedy",
        "david fincher serial killer mystery",
        "studio ghibli heartwarming adventure",
        "cillian murphy psychological thriller",
        "jordan peele social horror",
        "makoto shinkai romantic anime",
        "coen brothers dark comedy",
        "ryan gosling neo noir",
        "ari aster unsettling folk horror",
        "satoshi kon mind bending anime",
        "apple tv sci fi series",
        "tom cruise high stakes action",
        "florence pugh period drama",
        "ufotable intense action anime",
        "stanley kubrick cold psychological",
        "akira kurosawa epic samurai",
        "robert eggers atmospheric historical horror",
        "madhouse psychological thriller anime",
        "emma stone dark comedy",
    ]
    for ev in entity_vibes:
        seeds.append(_q(ev, "entity_vibe", expect_non_title=True, expected_intent="entity"))

    # 6. Compositional negation (35)
    negations = [
        ("not too scary thriller", ["scary", "gory"], ["Horror"], []),
        ("space survival without aliens", ["monsters_creatures"], [], ["alien", "xenomorph", "extraterrestrial"]),
        ("cozy anime without fighting", ["violent", "intense_action", "gory"], [], []),
        ("romantic comedy not cheesy", ["campy"], [], []),
        ("sci fi movie without time travel", ["time_loop"], [], ["time travel", "time loop"]),
        ("war movie without gore", ["gory"], [], []),
        ("mystery series without supernatural elements", ["supernatural"], [], ["ghost", "demon", "vampire", "magic"]),
        ("crime drama not too depressing", ["bleak", "tearjerker"], [], []),
        ("fantasy anime without isekai", ["isekai"], [], ["isekai", "reincarnated"]),
        ("horror movie without jump scares", ["campy"], [], ["slasher"]),
        ("heist movie without violence", ["violent", "gory"], [], []),
        ("superhero movie not dark", ["dark", "bleak", "gory"], [], []),
        ("psychological thriller without gore", ["gory"], [], []),
        ("post apocalyptic movie without zombies", ["monsters_creatures"], [], ["zombie", "undead"]),
        ("family movie without musical numbers", ["music_driven"], ["Music"], ["musical"]),
        ("romance movie without a sad ending", ["bleak", "tearjerker"], [], []),
        ("detective movie without intense action", ["intense_action", "violent"], [], []),
        ("anime series without romance", ["romantic"], ["Romance"], []),
        ("comedy movie not crude or gory", ["gory"], [], []),
        ("historical drama without war", ["historical_war", "violent"], ["War"], []),
        ("ghost story not scary", ["scary", "gory"], ["Horror"], []),
        ("survival movie without monsters", ["monsters_creatures", "supernatural"], [], ["monster", "creature", "alien"]),
        ("dark comedy without gore", ["gory"], [], []),
        ("teen drama not too bleak", ["bleak", "gory"], [], []),
        ("cyberpunk anime without heavy gore", ["gory"], [], []),
        ("christmas movie without romance", ["romantic"], ["Romance"], []),
        ("slow burn drama not depressing", ["bleak", "tearjerker"], [], []),
        ("action movie without guns", [], [], ["gunfight", "shootout", "sniper"]),
        ("mystery movie not scary", ["scary", "gory"], ["Horror"], []),
        ("fantasy movie without war battles", ["historical_war", "violent", "gory"], ["War"], []),
        ("high school anime without fighting", ["violent", "intense_action", "shonen"], [], []),
        ("spy thriller without over the top action", ["intense_action"], [], []),
        ("documentary not depressing", ["bleak", "tearjerker"], [], []),
        ("sci fi series without space battles", ["space_opera", "intense_action"], [], []),
        ("whodunit murder mystery not gory", ["gory", "scary"], ["Horror"], []),
    ]
    for q_text, f_tones, f_genres, f_kw in negations:
        seeds.append(
            _q(
                q_text,
                "compositional_negation",
                expect_non_title=True,
                expected_intent="semantic",
                forbidden_tones=f_tones,
                forbidden_genres=f_genres,
                forbidden_keywords=f_kw,
            )
        )

    # 7. Multi-constraint + setting-vs-release (35)
    multi = [
        ("90s korean thriller under 120m", {"year_min": 1990, "year_max": 1999, "country": "KR", "max_runtime": 120}, "release+country+runtime"),
        ("movie about 1969 moon landing", {"media_type": "movie"}, "setting-vs-release: 1969 is setting, not release"),
        ("japanese anime movie from the 80s", {"media_type": "anime", "is_movie": True, "year_min": 1980, "year_max": 1989}, "compound anime+movie"),
        ("short french comedy under 100 minutes", {"country": "FR", "max_runtime": 100}, "country+runtime"),
        ("2000s psychological thriller set in snow", {"year_min": 2000, "year_max": 2009}, "decade+setting"),
        ("british crime miniseries from the 2010s", {"country": "GB", "media_type": "series", "year_min": 2010, "year_max": 2019}, "country+series+decade"),
        ("movie set in 1920s paris", {"media_type": "movie"}, "setting-vs-release: 1920s is setting"),
        ("ww2 submarine thriller under 2 hours", {"max_runtime": 120}, "topic+runtime"),
        ("90s sci fi movie under 110m", {"media_type": "movie", "year_min": 1990, "year_max": 1999, "max_runtime": 110}, "decade+genre+runtime"),
        ("movie about 1970s investigative journalism", {"media_type": "movie"}, "setting-vs-release: 1970s is setting"),
        ("short animated movie under 90m", {"media_type": "movie", "max_runtime": 90}, "genre+runtime"),
        ("2020s mystery movie under 120m", {"media_type": "movie", "year_min": 2020, "year_max": 2029, "max_runtime": 120}, "decade+genre+runtime"),
        ("korean thriller movie from the 2000s", {"country": "KR", "media_type": "movie", "year_min": 2000, "year_max": 2009}, "country+movie+decade"),
        ("80s horror comedy under 100m", {"year_min": 1980, "year_max": 1989, "max_runtime": 100}, "decade+hybrid+runtime"),
        ("japanese anime series from the 90s", {"media_type": "anime", "is_movie": False, "year_min": 1990, "year_max": 1999}, "compound anime+series"),
        ("spanish thriller movie under 115m", {"country": "ES", "media_type": "movie", "max_runtime": 115}, "country+runtime"),
        ("movie set in 1980s cold war berlin", {"media_type": "movie"}, "setting-vs-release: 1980s is setting"),
        ("70s american neo noir movie", {"country": "US", "media_type": "movie", "year_min": 1970, "year_max": 1979}, "decade+country+style"),
        ("short horror movie under 95m", {"media_type": "movie", "max_runtime": 95}, "genre+runtime"),
        ("2010s korean romance series", {"country": "KR", "media_type": "series", "year_min": 2010, "year_max": 2019}, "decade+country+series"),
        ("movie about the 2008 financial crisis", {"media_type": "movie"}, "setting-vs-release: 2008 is subject"),
        ("french drama from the 1960s under 100m", {"country": "FR", "year_min": 1960, "year_max": 1969, "max_runtime": 100}, "country+decade+runtime"),
        ("anime movie under 100 minutes", {"media_type": "anime", "is_movie": True, "max_runtime": 100}, "compound anime+movie+runtime"),
        ("italian horror movie from the 70s", {"country": "IT", "media_type": "movie", "year_min": 1970, "year_max": 1979}, "country+genre+decade"),
        ("movie set during 1940s world war 2 london", {"media_type": "movie"}, "setting-vs-release: 1940s is setting"),
        ("90s rom com under 110 minutes", {"year_min": 1990, "year_max": 1999, "max_runtime": 110}, "decade+genre+runtime"),
        ("british sci fi series from the 2010s", {"country": "GB", "media_type": "series", "year_min": 2010, "year_max": 2019}, "country+series+decade"),
        ("2010s sci fi movie under 105m", {"media_type": "movie", "year_min": 2010, "year_max": 2019, "max_runtime": 105}, "decade+movie+runtime"),
        ("japanese live action movie from the 2000s", {"country": "JP", "media_type": "movie", "year_min": 2000, "year_max": 2009}, "country+live-action+decade"),
        ("movie about 1990s wall street fraud", {"media_type": "movie"}, "setting-vs-release: 1990s is setting"),
        ("short comedy movie under 90 minutes", {"media_type": "movie", "max_runtime": 90}, "genre+runtime"),
        ("80s action movie under 110m", {"media_type": "movie", "year_min": 1980, "year_max": 1989, "max_runtime": 110}, "decade+movie+runtime"),
        ("german thriller series from the 2010s", {"country": "DE", "media_type": "series", "year_min": 2010, "year_max": 2019}, "country+series+decade"),
        ("movie set in 1950s new york", {"media_type": "movie"}, "setting-vs-release: 1950s is setting"),
        ("2020s anime movie", {"media_type": "anime", "is_movie": True, "year_min": 2020, "year_max": 2029}, "compound anime+movie+decade"),
    ]
    for q_text, hc, note in multi:
        seeds.append(_q(q_text, "multi_constraint", expect_non_title=True, expected_intent="filter", hard_constraints=hc, notes=note))

    # 8. Idioms, micro-genres & tropes (35)
    idioms = [
        "eat the rich satire",
        "time loop",
        "unreliable narrator",
        "found family",
        "locked room mystery",
        "bottle episode thriller",
        "enemies to lovers",
        "slow burn folk horror",
        "cozy murder mystery",
        "gritty neo noir",
        "existential sci fi",
        "cathartic revenge thriller",
        "coming of age summer nostalgia",
        "cyberpunk corporate dystopia",
        "single location survival",
        "heist gone wrong",
        "fish out of water comedy",
        "mind bending plot twist",
        "whodunit mansion mystery",
        "underdog sports drama",
        "workplace dark comedy",
        "bittersweet tearjerker",
        "absurdist surreal comedy",
        "political intrigue backstabbing",
        "cozy slice of life",
        "road trip self discovery",
        "cat and mouse psychological thriller",
        "chosen one epic fantasy",
        "grounded gritty crime syndicate",
        "campy cult horror comedy",
        "cerebral hard sci fi",
        "bingeable mystery puzzle box",
        "melancholic lonely city romance",
        "music driven underdog drama",
        "female led survival thriller",
    ]
    for idiom in idioms:
        seeds.append(_q(idiom, "idioms_tropes", expect_non_title=True, expected_intent="semantic"))

    # 9. Non-English / Romaji / Acronyms (35)
    non_eng = [
        ("shingeki no kyojin", False, "exact_title", "romaji Attack on Titan"),
        ("ATLA", False, "exact_title", "acronym Avatar: The Last Airbender"),
        ("palme d'or winning movies", True, "entity", "prestigious award"),
        ("kimetsu no yaiba", False, "exact_title", "romaji Demon Slayer"),
        ("LOTR", False, "exact_title", "acronym Lord of the Rings"),
        ("jujutsu kaisen", False, "exact_title", "romaji/title"),
        ("boku no hero academia", False, "exact_title", "romaji My Hero Academia"),
        ("sen to chihiro", False, "exact_title", "romaji Spirited Away"),
        ("FMA", False, "exact_title", "acronym Fullmetal Alchemist"),
        ("HXH", False, "exact_title", "acronym Hunter x Hunter"),
        ("EVA", False, "exact_title", "acronym Neon Genesis Evangelion"),
        ("GOT", False, "exact_title", "acronym Game of Thrones"),
        ("la haine", False, "exact_title", "French title"),
        ("cidade de deus", False, "exact_title", "Portuguese title City of God"),
        ("el laberinto del fauno", False, "exact_title", "Spanish title Pan's Labyrinth"),
        ("kimi no na wa", False, "exact_title", "romaji Your Name"),
        ("sousou no frieren", False, "exact_title", "romaji Frieren"),
        ("hagane no renkinjutsushi", False, "exact_title", "romaji Fullmetal Alchemist"),
        ("hotaru no haka", False, "exact_title", "romaji Grave of the Fireflies"),
        ("mononoke hime", False, "exact_title", "romaji Princess Mononoke"),
        ("nordic noir crime series", True, "semantic", "international micro-genre"),
        ("french new wave cinema", True, "semantic", "film movement"),
        ("giallo italian thriller", True, "semantic", "international micro-genre"),
        ("wuxia martial arts", True, "semantic", "Chinese genre"),
        ("korean revenge thriller", True, "semantic", "international micro-genre"),
        ("cannes jury prize drama", True, "entity", "award + genre"),
        ("bollywood musical romance", True, "semantic", "Indian cinema"),
        ("spaghetti western", True, "semantic", "international subgenre"),
        ("italian neorealism classic", True, "semantic", "film movement"),
        ("hong kong action noir", True, "semantic", "international subgenre"),
        ("k-drama romantic comedy", True, "semantic", "Korean TV"),
        ("shonen battle anime", True, "semantic", "anime demographic"),
        ("seinen psychological anime", True, "semantic", "anime demographic"),
        ("oscar best international feature", True, "entity", "award category"),
        ("iyashikei healing anime", True, "semantic", "Japanese micro-genre"),
    ]
    for q_text, non_title, intent, note in non_eng:
        seeds.append(_q(q_text, "non_english_acronyms", expect_non_title=non_title, expected_intent=intent, notes=note))

    # 10. Recent (2024-2026) & hidden-gem tail queries (35)
    recent_tail = [
        ("dune part two", False, "exact_title", "2024 blockbuster"),
        ("anora", False, "exact_title", "2024 Palme d'Or / Best Picture"),
        ("the substance body horror", True, "semantic", "2024 body horror"),
        ("shogun 2024 samurai", True, "semantic", "2024 prestige series"),
        ("conclave vatican papal thriller", True, "semantic", "2024 thriller"),
        ("sinners 2025 vampire", True, "semantic", "2025 horror thriller"),
        ("frieren cozy fantasy anime", True, "semantic", "2023/2024 anime"),
        ("dandadan", False, "exact_title", "2024 anime"),
        ("flow animated cat flood movie", True, "semantic", "2024 Oscar animated"),
        ("the wild robot", False, "exact_title", "2024 animated film"),
        ("challengers tennis love triangle", True, "semantic", "2024 drama"),
        ("nosferatu 2024 gothic horror", True, "semantic", "2024 gothic horror"),
        ("one battle after another", False, "exact_title", "2025 PTA film"),
        ("kpop demon hunters", False, "exact_title", "2025 animated film"),
        ("mickey 17 sci fi clone", True, "semantic", "2025 Bong Joon-ho film"),
        ("inside out 2", False, "exact_title", "2024 Pixar"),
        ("wicked musical fantasy", True, "semantic", "2024 musical"),
        ("deadpool and wolverine", False, "exact_title", "2024 superhero"),
        ("project hail mary", False, "exact_title", "2026 sci-fi"),
        ("quiet japanese drama about a tokyo toilet cleaner", True, "semantic", "Perfect Days (2023) hidden gem"),
        ("irish dark comedy about ending a friendship on an island", True, "semantic", "The Banshees of Inisherin"),
        ("belgian coming of age drama about two best friends torn apart", True, "semantic", "Close (2022)"),
        ("scottish father daughter turkey holiday bittersweet memory", True, "semantic", "Aftersun (2022)"),
        ("danish teachers drinking experiment midlife crisis", True, "semantic", "Another Round (2020)"),
        ("taiwanese sprawling family portrait in taipei", True, "semantic", "Yi Yi (2000)"),
        ("polish black and white cold war jazz romance", True, "semantic", "Cold War (2018)"),
        ("south korean slow burn mystery missing woman burning greenhouses", True, "semantic", "Burning (2018)"),
        ("norwegian quarter life crisis woman navigating love in oslo", True, "semantic", "The Worst Person in the World"),
        ("minimalist sci fi about a lone worker on the moon with an ai", True, "semantic", "Moon (2009)"),
        ("low budget indie time travel movie built by engineers in a garage", True, "semantic", "Primer (2004)"),
        ("japanese animated film about a retired actress reliving her memories", True, "semantic", "Millennium Actress (2001)"),
        ("dinner party sci fi comet passing overhead parallel realities", True, "semantic", "Coherence (2013)"),
        ("french period lesbian romance painter on a coastal island", True, "semantic", "Portrait of a Lady on Fire"),
        ("korean american childhood sweethearts reuniting years later", True, "semantic", "Past Lives (2023)"),
        ("animated movie about a dog and a robot in 1980s new york", True, "semantic", "Robot Dreams (2023)"),
    ]
    for q_text, non_title, intent, note in recent_tail:
        seeds.append(_q(q_text, "recent_tail", expect_non_title=non_title, expected_intent=intent, notes=note))

    # Sanity check counts and uniqueness
    counts = Counter(s["archetype"] for s in seeds)
    assert len(seeds) == 350, f"Expected 350 queries, got {len(seeds)}"
    for arch in ARCHETYPES:
        assert counts[arch] == 35, f"Archetype {arch} has {counts[arch]} != 35"
    seen_q = set()
    for i, s in enumerate(seeds, 1):
        norm = s["query"].strip().lower()
        assert norm not in seen_q, f"Duplicate query: {s['query']}"
        seen_q.add(norm)
        s["qid"] = f"q{i:03d}"
    return seeds


# ---------------------------------------------------------------------------
# Catalog Loading & Title Resolution (Zero Hallucinated IMDb IDs)
# ---------------------------------------------------------------------------


def fold_norm(text: str) -> str:
    """Diacritic-folding + punctuation-stripping title normalization."""
    s = unicodedata.normalize("NFKD", text)
    s = "".join(ch for ch in s if not unicodedata.combining(ch))
    s = s.lower().replace("ß", "ss").replace("æ", "ae").replace("œ", "oe")
    s = re.sub(r"['’]s\b", "", s)
    s = re.sub(r"[^a-z0-9]+", " ", s).strip()
    return s


def strip_article(norm: str) -> str:
    for art in ("the ", "a ", "an "):
        if norm.startswith(art) and len(norm) > len(art) + 1:
            return norm[len(art):]
    return norm


class CatalogResolver:
    def __init__(self) -> None:
        self.by_id: Dict[str, Dict[str, Any]] = {}
        self.by_norm: Dict[str, List[Dict[str, Any]]] = defaultdict(list)
        self.by_noart: Dict[str, List[Dict[str, Any]]] = defaultdict(list)

    def _add_record(self, rec: Dict[str, Any]) -> None:
        cid = rec["id"]
        if cid in self.by_id:
            return
        self.by_id[cid] = rec
        titles = [rec["title"]] + list(rec.get("alt_titles") or [])
        seen_k = set()
        for t in titles:
            if not t:
                continue
            k = fold_norm(t)
            if not k or k in seen_k:
                continue
            seen_k.add(k)
            self.by_norm[k].append(rec)
            na = strip_article(k)
            if na != k:
                self.by_noart[na].append(rec)

    def load_v1_bin(self, path: Path) -> int:
        if not path.exists():
            return 0
        raw = path.read_bytes()
        fmt = "<4sIIHHIIIII"
        h_size = struct.calcsize(fmt)
        magic, ver, n, dim, n_tones, m_len, *_ = struct.unpack(fmt, raw[:h_size])
        if magic != b"PSRC" or ver != 1:
            raise ValueError(f"Expected PSRC v1 at {path}, got {magic!r} v{ver}")
        meta = json.loads(zlib.decompress(raw[h_size:h_size + m_len]).decode("utf-8"))
        count = 0
        for m in meta:
            gmask = int(m.get("gmask") or 0)
            genres = [g for i, g in enumerate(CANONICAL_GENRES) if gmask & (1 << i)]
            rec = {
                "id": str(m["id"]),
                "title": str(m["title"]),
                "media_type": str(m.get("type", "movie")),
                "year": int(m.get("year") or 0),
                "runtime": int(m.get("runtime") or 0),
                "country": str(m.get("country") or ""),
                "genres": genres,
                "notability": float(m.get("notability") or 0.0),
                "acclaim": float(m.get("acclaim") or 0.0),
                "alt_titles": [],
            }
            self._add_record(rec)
            count += 1
        return count

    def load_jsonl_catalog(self, path: Path) -> int:
        if not path or not path.exists():
            return 0
        count = 0
        with path.open("r", encoding="utf-8") as f:
            for line in f:
                line = line.strip()
                if not line:
                    continue
                m = json.loads(line)
                cid = str(m.get("id") or m.get("imdb_id") or "")
                if not cid or not m.get("title"):
                    continue
                rec = {
                    "id": cid,
                    "title": str(m["title"]),
                    "media_type": str(m.get("type") or m.get("media_type") or "movie"),
                    "year": int(m.get("year") or 0),
                    "runtime": int(m.get("runtime") or 0),
                    "country": str(m.get("country") or ""),
                    "genres": list(m.get("genres") or []),
                    "notability": float(m.get("notability") or 0.0),
                    "acclaim": float(m.get("acclaim") or 0.0),
                    "alt_titles": list(m.get("alt_titles") or []),
                }
                self._add_record(rec)
                count += 1
        return count

    def resolve(
        self,
        title: str,
        year: Optional[int] = None,
        media_type: Optional[str] = None,
    ) -> Optional[Dict[str, Any]]:
        k = fold_norm(title)
        if not k:
            return None
        cands = list(self.by_norm.get(k, []))
        if not cands:
            cands = list(self.by_noart.get(strip_article(k), []))
        if not cands:
            return None

        def score(rec: Dict[str, Any]) -> Tuple[int, int, float]:
            # Year match closeness
            y_score = 0
            if year and rec["year"]:
                diff = abs(rec["year"] - year)
                if diff == 0:
                    y_score = 4
                elif diff <= 1:
                    y_score = 3
                elif diff <= 2:
                    y_score = 2
                elif diff <= 4:
                    y_score = 1
                else:
                    y_score = -2
            # Media type match
            t_score = 0
            if media_type:
                mt = media_type.lower()
                rmt = rec["media_type"].lower()
                if mt == rmt:
                    t_score = 2
                elif (mt == "anime" and "Animation" in rec["genres"]) or (mt in ("movie", "series") and rmt == "anime"):
                    t_score = 1
            return (y_score, t_score, rec["notability"] + 0.25 * rec["acclaim"])

        best = max(cands, key=score)
        # Reject huge year mismatch if caller explicitly specified a year and there's no close match
        if year and best["year"] and abs(best["year"] - year) > 8 and len(cands) == 1:
            # Allow if exact title match is a known series/remake ambiguity only within 8 yrs, else still skip wrong remake
            return None
        return best

    def exact_matches(self, query: str, limit: int = 6) -> List[Dict[str, Any]]:
        k = fold_norm(query)
        cands = list(self.by_norm.get(k, []))
        if not cands:
            cands = list(self.by_noart.get(strip_article(k), []))
        cands.sort(key=lambda r: (r["notability"] + 0.3 * r["acclaim"]), reverse=True)
        return cands[:limit]


# ---------------------------------------------------------------------------
# Budget-Capped Dual LLM Judge Clients (Vertex Express + SubQ Savant 1.4)
# ---------------------------------------------------------------------------


class SpendTracker:
    def __init__(self, max_usd: float) -> None:
        self.max_usd = max_usd
        self._lock = threading.Lock()
        self.vertex_in = 0
        self.vertex_out = 0
        self.vertex_calls = 0
        self.subq_in = 0
        self.subq_out = 0
        self.subq_calls = 0

    def add_vertex(self, in_tok: int, out_tok: int) -> None:
        with self._lock:
            self.vertex_in += in_tok
            self.vertex_out += out_tok
            self.vertex_calls += 1

    def add_subq(self, in_tok: int, out_tok: int) -> None:
        with self._lock:
            self.subq_in += in_tok
            self.subq_out += out_tok
            self.subq_calls += 1

    def estimated_usd(self) -> float:
        with self._lock:
            v = (self.vertex_in / 1e6) * VERTEX_IN_COST_PER_M + (self.vertex_out / 1e6) * VERTEX_OUT_COST_PER_M
            s = (self.subq_in / 1e6) * SUBQ_IN_COST_PER_M + (self.subq_out / 1e6) * SUBQ_OUT_COST_PER_M
            return v + s

    def check_budget(self) -> None:
        spent = self.estimated_usd()
        if spent >= self.max_usd:
            raise RuntimeError(f"Budget cap reached: estimated ${spent:.3f} >= ${self.max_usd:.2f}")

    def summary(self) -> Dict[str, Any]:
        with self._lock:
            v_usd = (self.vertex_in / 1e6) * VERTEX_IN_COST_PER_M + (self.vertex_out / 1e6) * VERTEX_OUT_COST_PER_M
            s_usd = (self.subq_in / 1e6) * SUBQ_IN_COST_PER_M + (self.subq_out / 1e6) * SUBQ_OUT_COST_PER_M
            return {
                "vertex_calls": self.vertex_calls,
                "vertex_in_tokens": self.vertex_in,
                "vertex_out_tokens": self.vertex_out,
                "vertex_est_usd": round(v_usd, 4),
                "subq_calls": self.subq_calls,
                "subq_in_tokens": self.subq_in,
                "subq_out_tokens": self.subq_out,
                "subq_est_usd": round(s_usd, 4),
                "total_est_usd": round(v_usd + s_usd, 4),
            }


def _read_secret_file(path: Optional[Path], env_key: str = "", env_file_key: str = "") -> str:
    if path is None and env_file_key and os.environ.get(env_file_key):
        path = Path(os.environ[env_file_key])
    if path is not None:
        if not path.exists():
            raise FileNotFoundError(f"Required API key file not found: {path.name}")
        val = path.read_text(encoding="utf-8").strip()
        if not val:
            raise ValueError("API key file is empty")
        return val
    if env_key and os.environ.get(env_key):
        val = os.environ[env_key].strip()
        if val:
            return val
    raise ValueError(f"Missing API key: pass --*-key-file or set {env_key} / {env_file_key}")


def call_vertex_json(
    api_key: str,
    model: str,
    prompt: str,
    response_schema: Dict[str, Any],
    tracker: SpendTracker,
    *,
    thinking_budget: int = 128,
    max_retries: int = 4,
) -> Dict[str, Any]:
    tracker.check_budget()
    url = VERTEX_ENDPOINT_TMPL.format(model=model)
    payload = {
        "contents": [{"role": "user", "parts": [{"text": prompt}]}],
        "generationConfig": {
            "responseMimeType": "application/json",
            "responseSchema": response_schema,
            "temperature": 0.2,
            "thinkingConfig": {"thinkingBudget": thinking_budget},
        },
    }
    body = json.dumps(payload).encode("utf-8")
    last_err: Optional[Exception] = None
    for attempt in range(max_retries):
        req = urllib.request.Request(
            url,
            data=body,
            headers={"Content-Type": "application/json", "x-goog-api-key": api_key},
        )
        try:
            with urllib.request.urlopen(req, timeout=90) as resp:
                data = json.loads(resp.read().decode("utf-8"))
            usage = data.get("usageMetadata") or {}
            in_tok = int(usage.get("promptTokenCount") or 0)
            out_tok = int(usage.get("candidatesTokenCount") or 0) + int(usage.get("thoughtsTokenCount") or 0)
            tracker.add_vertex(in_tok, out_tok)
            text = data["candidates"][0]["content"]["parts"][0]["text"]
            return json.loads(text)
        except urllib.error.HTTPError as e:
            err_body = e.read().decode("utf-8", errors="replace")[:250]
            last_err = RuntimeError(f"Vertex HTTP {e.code}: {err_body}")
            if e.code in (429, 500, 502, 503, 504):
                time.sleep(min(2.0 * (2 ** attempt), 20.0))
                continue
            raise last_err
        except Exception as e:
            last_err = e
            time.sleep(min(1.5 * (2 ** attempt), 12.0))
    raise RuntimeError(f"Vertex call failed after {max_retries} attempts: {last_err}")


def call_subq_json(
    api_key: str,
    prompt: str,
    json_schema: Dict[str, Any],
    schema_name: str,
    tracker: SpendTracker,
    *,
    max_retries: int = 4,
) -> Dict[str, Any]:
    tracker.check_budget()
    payload = {
        "model": "subq-savant-1.4",
        "reasoning_effort": "low",
        "temperature": 1,
        "messages": [{"role": "user", "content": prompt}],
        "response_format": {
            "type": "json_schema",
            "json_schema": {
                "name": schema_name,
                "strict": True,
                "schema": json_schema,
            },
        },
    }
    body = json.dumps(payload).encode("utf-8")
    last_err: Optional[Exception] = None
    for attempt in range(max_retries):
        req = urllib.request.Request(
            SUBQ_ENDPOINT,
            data=body,
            headers={"Content-Type": "application/json", "Authorization": f"Bearer {api_key}"},
        )
        try:
            with urllib.request.urlopen(req, timeout=120) as resp:
                data = json.loads(resp.read().decode("utf-8"))
            usage = data.get("usage") or {}
            in_tok = int(usage.get("prompt_tokens") or 0)
            out_tok = int(usage.get("completion_tokens") or 0)
            tracker.add_subq(in_tok, out_tok)
            content = data["choices"][0]["message"]["content"]
            return json.loads(content)
        except urllib.error.HTTPError as e:
            err_body = e.read().decode("utf-8", errors="replace")[:250]
            last_err = RuntimeError(f"SubQ HTTP {e.code}: {err_body}")
            if e.code in (429, 500, 502, 503, 504):
                time.sleep(min(2.0 * (2 ** attempt), 20.0))
                continue
            raise last_err
        except Exception as e:
            last_err = e
            time.sleep(min(1.5 * (2 ** attempt), 12.0))
    raise RuntimeError(f"SubQ call failed after {max_retries} attempts: {last_err}")


# ---------------------------------------------------------------------------
# Schemas for Candidate Proposal & Cross-Grading
# ---------------------------------------------------------------------------

VERTEX_PROPOSAL_SCHEMA = {
    "type": "OBJECT",
    "properties": {
        "results": {
            "type": "ARRAY",
            "items": {
                "type": "OBJECT",
                "properties": {
                    "qid": {"type": "STRING"},
                    "matches": {
                        "type": "ARRAY",
                        "items": {
                            "type": "OBJECT",
                            "properties": {
                                "title": {"type": "STRING"},
                                "year": {"type": "INTEGER"},
                                "media_type": {"type": "STRING", "enum": ["movie", "series", "anime"]},
                                "grade": {"type": "INTEGER"},
                            },
                            "required": ["title", "year", "media_type", "grade"],
                        },
                    },
                    "forbidden": {
                        "type": "ARRAY",
                        "items": {
                            "type": "OBJECT",
                            "properties": {
                                "title": {"type": "STRING"},
                                "year": {"type": "INTEGER"},
                                "media_type": {"type": "STRING", "enum": ["movie", "series", "anime"]},
                            },
                            "required": ["title", "year", "media_type"],
                        },
                    },
                },
                "required": ["qid", "matches", "forbidden"],
            },
        }
    },
    "required": ["results"],
}

SUBQ_PROPOSAL_SCHEMA = {
    "type": "object",
    "properties": {
        "results": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "qid": {"type": "string"},
                    "matches": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "title": {"type": "string"},
                                "year": {"type": "integer"},
                                "media_type": {"type": "string", "enum": ["movie", "series", "anime"]},
                                "grade": {"type": "integer"},
                            },
                            "required": ["title", "year", "media_type", "grade"],
                            "additionalProperties": False,
                        },
                    },
                    "forbidden": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "title": {"type": "string"},
                                "year": {"type": "integer"},
                                "media_type": {"type": "string", "enum": ["movie", "series", "anime"]},
                            },
                            "required": ["title", "year", "media_type"],
                            "additionalProperties": False,
                        },
                    },
                },
                "required": ["qid", "matches", "forbidden"],
                "additionalProperties": False,
            },
        }
    },
    "required": ["results"],
    "additionalProperties": False,
}

VERTEX_GRADE_SCHEMA = {
    "type": "OBJECT",
    "properties": {
        "results": {
            "type": "ARRAY",
            "items": {
                "type": "OBJECT",
                "properties": {
                    "qid": {"type": "STRING"},
                    "judgments": {
                        "type": "ARRAY",
                        "items": {
                            "type": "OBJECT",
                            "properties": {
                                "cand_key": {"type": "STRING"},
                                "grade": {"type": "INTEGER"},
                                "violates_negation": {"type": "BOOLEAN"},
                            },
                            "required": ["cand_key", "grade", "violates_negation"],
                        },
                    },
                },
                "required": ["qid", "judgments"],
            },
        }
    },
    "required": ["results"],
}

SUBQ_GRADE_SCHEMA = {
    "type": "object",
    "properties": {
        "results": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "qid": {"type": "string"},
                    "judgments": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "cand_key": {"type": "string"},
                                "grade": {"type": "integer"},
                                "violates_negation": {"type": "boolean"},
                            },
                            "required": ["cand_key", "grade", "violates_negation"],
                            "additionalProperties": False,
                        },
                    },
                },
                "required": ["qid", "judgments"],
                "additionalProperties": False,
            },
        }
    },
    "required": ["results"],
    "additionalProperties": False,
}


def build_proposal_prompt(chunk: List[Dict[str, Any]]) -> str:
    lines = [
        "You are an expert film, TV, and anime relevance judge building an objective search benchmark.",
        "For EACH query below, list real, well-known English canonical titles (movies, TV series, or anime) that match the query.",
        "",
        "Rules:",
        "- Use exact common English title (e.g. 'Spirited Away', 'Attack on Titan', 'The Office', 'Parasite') and accurate release year.",
        "- media_type must be one of: 'movie', 'series', 'anime' (use 'anime' for Japanese animation movies & series).",
        "- Grade each match strictly on 2 or 3:",
        "    3 = Ideal / definitive match (exact title target, exact plot memory match, or textbook fulfillment of all vibes/constraints/negations).",
        "    2 = Strong relevant match (great recommendation fulfilling the query).",
        "- For exact_colliding / typos / romaji / acronym queries targeting a specific work, give 3 to the exact target(s) (including major colliding adaptations like The Office US & UK, Dune 2021 & 1984) and 2 to direct sequels/remakes.",
        "- For plot_memory queries, give 3 to the exact remembered title and optionally 2 to closely similar titles if any.",
        "- For semantic / analogy / entity / negation / multi_constraint / idiom / recent_tail queries, provide 6 to 8 diverse, accurate matches.",
        "- Respect ALL constraints carefully: release decade vs setting decade (e.g. 'movie about 1969 moon landing' means SET in 1969, NOT released in 1969!), runtime limits, country, media type, and explicit negations ('without X', 'not Y').",
        "- In `forbidden`: ONLY for queries with explicit negation ('without X', 'not Y') or hard exclusions, list 3-5 famous counter-example titles that VIOLATE the negation (e.g. for 'space survival without aliens', list Alien (1979), Aliens (1986), Life (2017)). For non-negation queries, return `forbidden: []`.",
        "",
        "Queries:",
    ]
    for item in chunk:
        extra = []
        if item["forbidden_tones"] or item["forbidden_keywords"]:
            extra.append("NEGATION QUERY")
        if item["hard_constraints"]:
            extra.append(f"constraints={json.dumps(item['hard_constraints'])}")
        if item["notes"] and "near-miss to" not in item["notes"]:
            extra.append(f"note={item['notes']}")
        suffix = f" ({'; '.join(extra)})" if extra else ""
        lines.append(f"- {item['qid']} [{item['archetype']}]: \"{item['query']}\"{suffix}")
    return "\n".join(lines)


def build_grade_prompt(batch: List[Dict[str, Any]]) -> str:
    lines = [
        "You are an independent film, TV, and anime relevance judge grading search candidates on a 0-3 scale.",
        "Grade EVERY listed candidate for EACH query strictly and honestly:",
        "  3 = Ideal / definitive match (exact target title/plot, or satisfies EVERY vibe, entity, constraint, and negation).",
        "  2 = Strong relevant match (clearly fits the user's request and constraints).",
        "  1 = Weak / partial match (misses a key constraint, wrong era/medium, or only tangentially related).",
        "  0 = Irrelevant OR violates an explicit negation ('without X' / 'not Y') or hard constraint.",
        "",
        "Also set `violates_negation: true` ONLY if the query contains an explicit negation ('without X', 'not Y') AND the candidate clearly violates that negated attribute; otherwise `false`.",
        "Return EVERY `cand_key` provided for each `qid`.",
        "",
        "Queries & Candidates:",
    ]
    for item in batch:
        lines.append(f"\n{item['qid']} [{item['archetype']}]: \"{item['query']}\"")
        for c in item["candidates"]:
            lines.append(f"  - {c['cand_key']}: {c['title']} ({c['year']}, {c['media_type']})")
    return "\n".join(lines)


# ---------------------------------------------------------------------------
# Agreement Metrics
# ---------------------------------------------------------------------------


def compute_agreement_stats(pairs: List[Tuple[int, int]]) -> Dict[str, Any]:
    if not pairs:
        return {"n_pairs": 0}
    n = len(pairs)
    exact = sum(1 for a, b in pairs if a == b) / n
    within1 = sum(1 for a, b in pairs if abs(a - b) <= 1) / n
    # Pearson correlation
    ma = sum(a for a, _ in pairs) / n
    mb = sum(b for _, b in pairs) / n
    cov = sum((a - ma) * (b - mb) for a, b in pairs)
    va = sum((a - ma) ** 2 for a, _ in pairs)
    vb = sum((b - mb) ** 2 for _, b in pairs)
    corr = cov / math.sqrt(va * vb) if va > 0 and vb > 0 else 0.0
    # Quadratic weighted kappa on 0..3
    k = 4
    obs = [[0] * k for _ in range(k)]
    hist_a = [0] * k
    hist_b = [0] * k
    for a, b in pairs:
        a = max(0, min(3, a))
        b = max(0, min(3, b))
        obs[a][b] += 1
        hist_a[a] += 1
        hist_b[b] += 1
    num = 0.0
    den = 0.0
    for i in range(k):
        for j in range(k):
            w = ((i - j) ** 2) / ((k - 1) ** 2)
            e = (hist_a[i] * hist_b[j]) / n
            num += w * obs[i][j]
            den += w * e
    qwk = 1.0 - (num / den) if den > 0 else 1.0
    return {
        "n_pairs": n,
        "exact_agree": round(exact, 4),
        "within1_agree": round(within1, 4),
        "pearson_r": round(corr, 4),
        "quad_weighted_kappa": round(qwk, 4),
    }


# ---------------------------------------------------------------------------
# Main Orchestration
# ---------------------------------------------------------------------------


def load_cache(path: Path) -> Dict[str, Any]:
    if path.exists():
        try:
            return json.loads(path.read_text(encoding="utf-8"))
        except Exception:
            return {}
    return {}


def save_cache(path: Path, data: Dict[str, Any]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")
    tmp.replace(path)


def run_proposals(
    seeds: List[Dict[str, Any]],
    judge: str,
    api_key: str,
    vertex_model: str,
    tracker: SpendTracker,
    cache_path: Path,
    chunk_size: int,
    concurrency: int,
) -> Dict[str, Dict[str, Any]]:
    cache = load_cache(cache_path)
    missing = [s for s in seeds if s["qid"] not in cache]
    if not missing:
        print(f"[{judge}] proposals: all {len(seeds)} loaded from cache.")
        return cache

    chunks = [missing[i:i + chunk_size] for i in range(0, len(missing), chunk_size)]
    print(f"[{judge}] proposing candidates for {len(missing)} queries in {len(chunks)} chunks (size={chunk_size}, workers={concurrency})...")
    lock = threading.Lock()
    done = 0

    def worker(ch: List[Dict[str, Any]]) -> Tuple[int, Dict[str, Any]]:
        prompt = build_proposal_prompt(ch)
        if judge == "vertex":
            resp = call_vertex_json(api_key, vertex_model, prompt, VERTEX_PROPOSAL_SCHEMA, tracker)
        else:
            resp = call_subq_json(api_key, prompt, SUBQ_PROPOSAL_SCHEMA, "eval_proposals", tracker)
        out = {}
        for r in resp.get("results") or []:
            qid = str(r.get("qid") or "")
            if qid:
                out[qid] = r
        return len(ch), out

    with concurrent.futures.ThreadPoolExecutor(max_workers=concurrency) as ex:
        futs = [ex.submit(worker, ch) for ch in chunks]
        for fut in concurrent.futures.as_completed(futs):
            n_ch, res_map = fut.result()
            with lock:
                cache.update(res_map)
                done += n_ch
                if done % 50 < n_ch or done == len(missing):
                    save_cache(cache_path, cache)
                    print(f"  [{judge}] proposals {done}/{len(missing)} | est_usd=${tracker.estimated_usd():.3f}", flush=True)
    save_cache(cache_path, cache)

    # Single retry pass for any dropped qid
    still_missing = [s for s in seeds if s["qid"] not in cache]
    if still_missing:
        print(f"  [{judge}] retrying {len(still_missing)} dropped qids...")
        for i in range(0, len(still_missing), chunk_size):
            ch = still_missing[i:i + chunk_size]
            _, res_map = worker(ch)
            cache.update(res_map)
        save_cache(cache_path, cache)
    return cache


def run_cross_grading(
    tasks: List[Dict[str, Any]],
    judge: str,
    api_key: str,
    vertex_model: str,
    tracker: SpendTracker,
    cache_path: Path,
    chunk_size: int,
    concurrency: int,
) -> Dict[str, Dict[str, Dict[str, Any]]]:
    cache = load_cache(cache_path)
    # Filter to tasks with uncached cand_keys
    pending: List[Dict[str, Any]] = []
    for t in tasks:
        qid = t["qid"]
        existing = cache.get(qid, {})
        rem = [c for c in t["candidates"] if c["cand_key"] not in existing]
        if rem:
            pending.append({**t, "candidates": rem})

    if not pending:
        print(f"[{judge}] cross-grading: all cached.")
        return cache

    chunks = [pending[i:i + chunk_size] for i in range(0, len(pending), chunk_size)]
    total_cands = sum(len(t["candidates"]) for t in pending)
    print(f"[{judge}] cross-grading {total_cands} candidates across {len(pending)} queries in {len(chunks)} chunks...")
    lock = threading.Lock()
    done = 0

    def worker(ch: List[Dict[str, Any]]) -> Tuple[int, Dict[str, Dict[str, Any]]]:
        prompt = build_grade_prompt(ch)
        if judge == "vertex":
            resp = call_vertex_json(api_key, vertex_model, prompt, VERTEX_GRADE_SCHEMA, tracker)
        else:
            resp = call_subq_json(api_key, prompt, SUBQ_GRADE_SCHEMA, "eval_grades", tracker)
        out: Dict[str, Dict[str, Any]] = {}
        for r in resp.get("results") or []:
            qid = str(r.get("qid") or "")
            if not qid:
                continue
            jmap = {}
            for j in r.get("judgments") or []:
                ck = str(j.get("cand_key") or "")
                if ck:
                    jmap[ck] = {
                        "grade": max(0, min(3, int(j.get("grade", 0)))),
                        "violates_negation": bool(j.get("violates_negation", False)),
                    }
            out[qid] = jmap
        return len(ch), out

    with concurrent.futures.ThreadPoolExecutor(max_workers=concurrency) as ex:
        futs = [ex.submit(worker, ch) for ch in chunks]
        for fut in concurrent.futures.as_completed(futs):
            n_ch, res_map = fut.result()
            with lock:
                for qid, jmap in res_map.items():
                    cache.setdefault(qid, {}).update(jmap)
                done += n_ch
                if done % 50 < n_ch or done == len(pending):
                    save_cache(cache_path, cache)
                    print(f"  [{judge}] cross-graded {done}/{len(pending)} queries | est_usd=${tracker.estimated_usd():.3f}", flush=True)
    save_cache(cache_path, cache)
    return cache


def main() -> None:
    ap = argparse.ArgumentParser(description="Build 350-query dual-judge Golden Benchmark (eval_queries.jsonl)")
    ap.add_argument("--v1-index", type=Path, default=DEFAULT_V1_INDEX, help="Path to polar-search-v1.bin for catalog ID resolution")
    ap.add_argument("--extra-catalog", type=Path, default=None, help="Optional catalog_v2.jsonl for extra ID resolution")
    ap.add_argument("--out", type=Path, default=Path(__file__).resolve().parent / "eval_queries.jsonl")
    ap.add_argument("--cache-dir", type=Path, default=Path(tempfile.gettempdir()) / "polar-eval-cache")
    ap.add_argument("--vertex-key-file", type=Path, default=None, help="Path to Vertex AI Express API key file (or set VERTEX_API_KEY / VERTEX_API_KEY_FILE)")
    ap.add_argument("--subq-key-file", type=Path, default=None, help="Path to SubQ API key file (or set SUBQ_API_KEY / SUBQ_API_KEY_FILE)")
    ap.add_argument("--vertex-model", default="gemini-3.8-flash")
    ap.add_argument("--chunk-size", type=int, default=5, help="Queries per LLM call (must be <= 5 for SubQ)")
    ap.add_argument("--vertex-concurrency", type=int, default=8)
    ap.add_argument("--subq-concurrency", type=int, default=6)
    ap.add_argument("--max-usd", type=float, default=4.50, help="Hard USD budget ceiling")
    ap.add_argument("--limit", type=int, default=0, help="Optional limit for smoke testing (0 = all 350)")
    args = ap.parse_args()

    if args.chunk_size > 5:
        raise SystemExit("chunk-size must be <= 5 for SubQ Savant 1.4")

    seeds = build_seed_queries()
    if args.limit > 0:
        seeds = seeds[:args.limit]

    resolver = CatalogResolver()
    n_v1 = resolver.load_v1_bin(args.v1_index)
    n_ext = resolver.load_jsonl_catalog(args.extra_catalog) if args.extra_catalog else 0
    print(f"Loaded catalog resolver: {n_v1} v1 titles + {n_ext} extra titles -> {len(resolver.by_id)} unique IDs")

    vertex_key = _read_secret_file(args.vertex_key_file, env_key="VERTEX_API_KEY", env_file_key="VERTEX_API_KEY_FILE")
    subq_key = _read_secret_file(args.subq_key_file, env_key="SUBQ_API_KEY", env_file_key="SUBQ_API_KEY_FILE")
    tracker = SpendTracker(max_usd=args.max_usd)

    args.cache_dir.mkdir(parents=True, exist_ok=True)
    v_prop_cache = args.cache_dir / "vertex_proposals.json"
    s_prop_cache = args.cache_dir / "subq_proposals.json"
    v_grade_cache = args.cache_dir / "vertex_xgrades.json"
    s_grade_cache = args.cache_dir / "subq_xgrades.json"

    # Step 1: Independent candidate proposals from BOTH judges in parallel
    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as top_ex:
        fv = top_ex.submit(
            run_proposals,
            seeds, "vertex", vertex_key, args.vertex_model, tracker,
            v_prop_cache, args.chunk_size, args.vertex_concurrency,
        )
        fs = top_ex.submit(
            run_proposals,
            seeds, "subq", subq_key, args.vertex_model, tracker,
            s_prop_cache, args.chunk_size, args.subq_concurrency,
        )
        v_props = fv.result()
        s_props = fs.result()

    # Step 2: Merge & resolve candidates against real catalog, prepare cross-grading batches
    merged_by_qid: Dict[str, Dict[str, Dict[str, Any]]] = {}
    need_vertex_grade: List[Dict[str, Any]] = []
    need_subq_grade: List[Dict[str, Any]] = []

    for s in seeds:
        qid = s["qid"]
        cands: Dict[str, Dict[str, Any]] = {}

        def upsert(title: str, year: int, media_type: str, source: str, grade: Optional[int], forbidden: bool) -> None:
            rec = resolver.resolve(title, year=year if year > 0 else None, media_type=media_type)
            if rec is not None:
                ck = rec["id"]
                entry = cands.setdefault(ck, {
                    "cand_key": ck,
                    "id": rec["id"],
                    "title": rec["title"],
                    "year": rec["year"],
                    "media_type": rec["media_type"],
                    "in_catalog": True,
                    "grade_vertex": None,
                    "grade_subq": None,
                    "viol_vertex": False,
                    "viol_subq": False,
                    "explicit_forbidden": False,
                })
            else:
                norm_t = fold_norm(title)
                if not norm_t:
                    return
                ck = f"title:{norm_t}:{year}"
                entry = cands.setdefault(ck, {
                    "cand_key": ck,
                    "id": None,
                    "title": title.strip(),
                    "year": int(year or 0),
                    "media_type": media_type or "movie",
                    "in_catalog": False,
                    "grade_vertex": None,
                    "grade_subq": None,
                    "viol_vertex": False,
                    "viol_subq": False,
                    "explicit_forbidden": False,
                })
            if forbidden:
                entry["explicit_forbidden"] = True
                if source == "vertex":
                    entry["grade_vertex"] = 0
                    entry["viol_vertex"] = True
                elif source == "subq":
                    entry["grade_subq"] = 0
                    entry["viol_subq"] = True
            elif grade is not None:
                g = max(0, min(3, int(grade)))
                if source == "vertex":
                    entry["grade_vertex"] = max(entry["grade_vertex"], g) if entry["grade_vertex"] is not None else g
                elif source == "subq":
                    entry["grade_subq"] = max(entry["grade_subq"], g) if entry["grade_subq"] is not None else g

        # Exact catalog collisions for exact_colliding queries
        if s["archetype"] == "exact_colliding":
            for rec in resolver.exact_matches(s["query"], limit=5):
                upsert(rec["title"], rec["year"], rec["media_type"], "catalog", None, False)

        vp = v_props.get(qid) or {}
        for m in vp.get("matches") or []:
            upsert(m.get("title", ""), int(m.get("year") or 0), m.get("media_type", "movie"), "vertex", m.get("grade", 2), False)
        for m in vp.get("forbidden") or []:
            upsert(m.get("title", ""), int(m.get("year") or 0), m.get("media_type", "movie"), "vertex", 0, True)

        sp = s_props.get(qid) or {}
        for m in sp.get("matches") or []:
            upsert(m.get("title", ""), int(m.get("year") or 0), m.get("media_type", "movie"), "subq", m.get("grade", 2), False)
        for m in sp.get("forbidden") or []:
            upsert(m.get("title", ""), int(m.get("year") or 0), m.get("media_type", "movie"), "subq", 0, True)

        merged_by_qid[qid] = cands

        v_need = [c for c in cands.values() if c["grade_vertex"] is None]
        s_need = [c for c in cands.values() if c["grade_subq"] is None]
        if v_need:
            need_vertex_grade.append({"qid": qid, "query": s["query"], "archetype": s["archetype"], "candidates": v_need})
        if s_need:
            need_subq_grade.append({"qid": qid, "query": s["query"], "archetype": s["archetype"], "candidates": s_need})

    # Step 3: Cross-grade single-judge candidates so BOTH judges grade EVERY candidate
    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as top_ex:
        fv = top_ex.submit(
            run_cross_grading,
            need_vertex_grade, "vertex", vertex_key, args.vertex_model, tracker,
            v_grade_cache, args.chunk_size, args.vertex_concurrency,
        )
        fs = top_ex.submit(
            run_cross_grading,
            need_subq_grade, "subq", subq_key, args.vertex_model, tracker,
            s_grade_cache, args.chunk_size, args.subq_concurrency,
        )
        v_xg = fv.result()
        s_xg = fs.result()

    # Step 4: Assemble final consensus eval_queries.jsonl
    agreement_pairs: List[Tuple[int, int]] = []
    total_resolved = 0
    total_unresolved = 0
    total_rel_per_q: List[int] = []

    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("w", encoding="utf-8") as fout:
        for s in seeds:
            qid = s["qid"]
            cands = merged_by_qid[qid]
            vx = v_xg.get(qid) or {}
            sx = s_xg.get(qid) or {}

            qrels: Dict[str, int] = {}
            qrels_by_title: Dict[str, int] = {}
            forbidden_ids: List[str] = []
            forbidden_titles: List[str] = []
            judge_details: List[Dict[str, Any]] = []

            for ck, c in cands.items():
                gv = c["grade_vertex"]
                gs = c["grade_subq"]
                vv = c["viol_vertex"]
                vs = c["viol_subq"]
                if gv is None and ck in vx:
                    gv = vx[ck]["grade"]
                    vv = vv or vx[ck]["violates_negation"]
                if gs is None and ck in sx:
                    gs = sx[ck]["grade"]
                    vs = vs or sx[ck]["violates_negation"]

                if gv is not None and gs is not None:
                    agreement_pairs.append((gv, gs))
                    # Conservative consensus: floor((gv + gs) / 2) prevents single-judge inflation
                    # while preserving strong agreement: (3,3)->3, (3,2)->2, (2,2)->2, (2,1)->1, (1,0)->0
                    consensus = (gv + gs) // 2
                    viol = bool((vv and vs) or (c["explicit_forbidden"] and consensus == 0))
                elif gv is not None:
                    consensus = gv
                    viol = bool(vv or c["explicit_forbidden"])
                elif gs is not None:
                    consensus = gs
                    viol = bool(vs or c["explicit_forbidden"])
                else:
                    consensus = 0
                    viol = False

                if viol:
                    consensus = 0

                if c["id"]:
                    total_resolved += 1
                    qrels[c["id"]] = max(qrels.get(c["id"], 0), consensus) if not viol else 0
                    if viol and c["id"] not in forbidden_ids:
                        forbidden_ids.append(c["id"])
                else:
                    total_unresolved += 1
                    tkey = f"{fold_norm(c['title'])}|{c['year']}"
                    qrels_by_title[tkey] = max(qrels_by_title.get(tkey, 0), consensus) if not viol else 0
                    if viol and tkey not in forbidden_titles:
                        forbidden_titles.append(tkey)

                judge_details.append({
                    "id": c["id"],
                    "title": c["title"],
                    "year": c["year"],
                    "media_type": c["media_type"],
                    "grade": consensus,
                    "grade_vertex": gv,
                    "grade_subq": gs,
                    "violates_negation": viol,
                })

            judge_details.sort(key=lambda d: (-d["grade"], d["title"]))
            n_rel = sum(1 for g in qrels.values() if g >= 1) + sum(1 for g in qrels_by_title.values() if g >= 1)
            total_rel_per_q.append(n_rel)

            record = {
                "qid": qid,
                "query": s["query"],
                "archetype": s["archetype"],
                "expect_non_title": s["expect_non_title"],
                "expected_intent": s["expected_intent"],
                "forbidden_tones": s["forbidden_tones"],
                "forbidden_genres": s["forbidden_genres"],
                "forbidden_keywords": s["forbidden_keywords"],
                "hard_constraints": s["hard_constraints"],
                "qrels": qrels,
                "qrels_by_title": qrels_by_title,
                "forbidden_ids": forbidden_ids,
                "forbidden_titles": forbidden_titles,
                "judge_details": judge_details,
            }
            fout.write(json.dumps(record, ensure_ascii=False) + "\n")

    agree = compute_agreement_stats(agreement_pairs)
    spend = tracker.summary()
    print("\n=== Golden Benchmark Build Complete ===")
    print(f"Output:           {args.out} ({len(seeds)} queries)")
    print(f"Resolved in cat:  {total_resolved} | Title-fallback (new/tail): {total_unresolved}")
    print(f"Avg rel/query:    {sum(total_rel_per_q) / max(1, len(total_rel_per_q)):.2f} (min={min(total_rel_per_q)}, max={max(total_rel_per_q)})")
    print(f"Dual-Judge Agree: {json.dumps(agree)}")
    print(f"Spend Summary:    {json.dumps(spend)}")


if __name__ == "__main__":
    main()
