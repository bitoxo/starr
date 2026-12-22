-- "Your mixes": up to five playlists, one for each corner of a member's
-- taste. Each is a mix of its own (`your_mix_1` to `your_mix_5`), with its
-- own editions and playlist; the member turns them on and off together.
--
-- Members who have mixes on get them too, built at the next run. Those with
-- mixes off get them when they turn mixes on again, like any family they
-- never chose. Additive: an older release ignores these rows.
INSERT INTO mix (member_id, family, enabled)
SELECT s.member_id, f.value, 1
FROM mix_setting s, json_each('["your_mix_1","your_mix_2","your_mix_3","your_mix_4","your_mix_5"]') f
WHERE true
ON CONFLICT (member_id, family) DO NOTHING;

UPDATE mix_setting SET build_after = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE build_after > strftime('%Y-%m-%dT%H:%M:%fZ', 'now');
