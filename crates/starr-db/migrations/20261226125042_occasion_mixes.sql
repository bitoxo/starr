-- The mixes to wind down, for a party and for sport.
--
-- Members who have mixes on get them too, built at the next run. No row means
-- never offered, `enabled = 0` turned off: those with mixes off get them when
-- they turn mixes on again, like any family they never chose. Additive: an
-- older release ignores these rows.
INSERT INTO mix (member_id, family, enabled)
SELECT s.member_id, f.value, 1
FROM mix_setting s, json_each('["wind_down", "party", "sport"]') f
WHERE true
ON CONFLICT (member_id, family) DO NOTHING;

UPDATE mix_setting SET build_after = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE build_after > strftime('%Y-%m-%dT%H:%M:%fZ', 'now');
