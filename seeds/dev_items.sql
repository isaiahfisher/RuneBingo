-- Temporary development data: placeholder RS3 item names and item sets.
-- Not real drop data. Safe to run repeatedly.

INSERT INTO pvm_bingo.items (name) VALUES
    ('Bandos chestplate'),
    ('Bandos tassets'),
    ('Bandos boots'),
    ('Bandos hilt'),
    ('Armadyl helmet'),
    ('Armadyl chestplate'),
    ('Armadyl chainskirt'),
    ('Armadyl hilt'),
    ('Zamorak hilt'),
    ('Saradomin hilt'),
    ('Staff of Armadyl'),
    ('Godsword shard 1'),
    ('Godsword shard 2'),
    ('Godsword shard 3'),
    ('Torva full helm'),
    ('Torva platebody'),
    ('Torva platelegs'),
    ('Pernix cowl'),
    ('Pernix body'),
    ('Pernix chaps'),
    ('Virtus mask'),
    ('Virtus robe top'),
    ('Virtus robe legs'),
    ('Zaryte bow'),
    ('Zaryte vambraces'),
    ('Staff of Sliske'),
    ('Seismic wand'),
    ('Seismic singularity'),
    ('Cywir elements'),
    ('Drygore longsword'),
    ('Drygore rapier'),
    ('Drygore mace'),
    ('Off-hand drygore longsword'),
    ('Ascension crossbow'),
    ('Ascension grips'),
    ('Dragon claw'),
    ('Dragon rider lance'),
    ('Dragon kiteshield'),
    ('Draconic visage'),
    ('Shield of Saradomin'),
    ('Spirit shield'),
    ('Ancient warriors'' equipment'),
    ('Vorago''s cape'),
    ('Scripture of Wen'),
    ('Scripture of Jas'),
    ('Scripture of Ful'),
    ('Scripture of Bik'),
    ('Tectonic energy'),
    ('Crystal triskelion fragment 1'),
    ('Crystal triskelion fragment 2'),
    ('Crystal triskelion fragment 3'),
    ('Fleeting boots'),
    ('Elite dragon mask'),
    ('Barrows gloves'),
    ('Third age full helmet'),
    ('Kalphite king''s tail'),
    ('Blade of Nymora'),
    ('Blade of Avaryss'),
    ('Nex''s wings'),
    ('Pet Kalphite King'),
    ('Telos pet'),
    ('Araxxi''s web'),
    ('Araxxi''s fang'),
    ('Araxxi''s eye'),
    ('Rune platebody'),
    ('Chaotic rapier'),
    ('Chaotic maul'),
    ('Chaotic staff'),
    ('Chaotic crossbow'),
    ('Reaper''s blade')
ON CONFLICT ((LOWER(name))) DO NOTHING;

WITH new_set AS (
    INSERT INTO pvm_bingo.item_sets (name) VALUES ('GWD1 hilts')
    ON CONFLICT ((LOWER(name))) DO NOTHING
    RETURNING id
)
INSERT INTO pvm_bingo.item_set_items (item_set_id, item_id)
SELECT new_set.id, i.id
FROM new_set
JOIN pvm_bingo.items i ON LOWER(i.name) IN ('bandos hilt', 'armadyl hilt', 'zamorak hilt', 'saradomin hilt');

WITH new_set AS (
    INSERT INTO pvm_bingo.item_sets (name) VALUES ('Godsword shards')
    ON CONFLICT ((LOWER(name))) DO NOTHING
    RETURNING id
)
INSERT INTO pvm_bingo.item_set_items (item_set_id, item_id)
SELECT new_set.id, i.id
FROM new_set
JOIN pvm_bingo.items i ON LOWER(i.name) IN ('godsword shard 1', 'godsword shard 2', 'godsword shard 3');

WITH new_set AS (
    INSERT INTO pvm_bingo.item_sets (name) VALUES ('Bandos armour')
    ON CONFLICT ((LOWER(name))) DO NOTHING
    RETURNING id
)
INSERT INTO pvm_bingo.item_set_items (item_set_id, item_id)
SELECT new_set.id, i.id
FROM new_set
JOIN pvm_bingo.items i ON LOWER(i.name) IN ('bandos chestplate', 'bandos tassets', 'bandos boots');

WITH new_set AS (
    INSERT INTO pvm_bingo.item_sets (name) VALUES ('Armadyl armour')
    ON CONFLICT ((LOWER(name))) DO NOTHING
    RETURNING id
)
INSERT INTO pvm_bingo.item_set_items (item_set_id, item_id)
SELECT new_set.id, i.id
FROM new_set
JOIN pvm_bingo.items i ON LOWER(i.name) IN ('armadyl helmet', 'armadyl chestplate', 'armadyl chainskirt');

WITH new_set AS (
    INSERT INTO pvm_bingo.item_sets (name) VALUES ('Torva')
    ON CONFLICT ((LOWER(name))) DO NOTHING
    RETURNING id
)
INSERT INTO pvm_bingo.item_set_items (item_set_id, item_id)
SELECT new_set.id, i.id
FROM new_set
JOIN pvm_bingo.items i ON LOWER(i.name) IN ('torva full helm', 'torva platebody', 'torva platelegs');

WITH new_set AS (
    INSERT INTO pvm_bingo.item_sets (name) VALUES ('Pernix')
    ON CONFLICT ((LOWER(name))) DO NOTHING
    RETURNING id
)
INSERT INTO pvm_bingo.item_set_items (item_set_id, item_id)
SELECT new_set.id, i.id
FROM new_set
JOIN pvm_bingo.items i ON LOWER(i.name) IN ('pernix cowl', 'pernix body', 'pernix chaps');

WITH new_set AS (
    INSERT INTO pvm_bingo.item_sets (name) VALUES ('Virtus')
    ON CONFLICT ((LOWER(name))) DO NOTHING
    RETURNING id
)
INSERT INTO pvm_bingo.item_set_items (item_set_id, item_id)
SELECT new_set.id, i.id
FROM new_set
JOIN pvm_bingo.items i ON LOWER(i.name) IN ('virtus mask', 'virtus robe top', 'virtus robe legs');

WITH new_set AS (
    INSERT INTO pvm_bingo.item_sets (name) VALUES ('Drygore weapons')
    ON CONFLICT ((LOWER(name))) DO NOTHING
    RETURNING id
)
INSERT INTO pvm_bingo.item_set_items (item_set_id, item_id)
SELECT new_set.id, i.id
FROM new_set
JOIN pvm_bingo.items i ON LOWER(i.name) IN ('drygore longsword', 'drygore rapier', 'drygore mace');

WITH new_set AS (
    INSERT INTO pvm_bingo.item_sets (name) VALUES ('Vorago scriptures')
    ON CONFLICT ((LOWER(name))) DO NOTHING
    RETURNING id
)
INSERT INTO pvm_bingo.item_set_items (item_set_id, item_id)
SELECT new_set.id, i.id
FROM new_set
JOIN pvm_bingo.items i ON LOWER(i.name) IN ('scripture of wen', 'scripture of jas', 'scripture of ful', 'scripture of bik');

WITH new_set AS (
    INSERT INTO pvm_bingo.item_sets (name) VALUES ('Triskelion fragments')
    ON CONFLICT ((LOWER(name))) DO NOTHING
    RETURNING id
)
INSERT INTO pvm_bingo.item_set_items (item_set_id, item_id)
SELECT new_set.id, i.id
FROM new_set
JOIN pvm_bingo.items i ON LOWER(i.name) IN ('crystal triskelion fragment 1', 'crystal triskelion fragment 2', 'crystal triskelion fragment 3');

WITH new_set AS (
    INSERT INTO pvm_bingo.item_sets (name) VALUES ('Araxxi drops')
    ON CONFLICT ((LOWER(name))) DO NOTHING
    RETURNING id
)
INSERT INTO pvm_bingo.item_set_items (item_set_id, item_id)
SELECT new_set.id, i.id
FROM new_set
JOIN pvm_bingo.items i ON LOWER(i.name) IN ('araxxi''s web', 'araxxi''s fang', 'araxxi''s eye');
