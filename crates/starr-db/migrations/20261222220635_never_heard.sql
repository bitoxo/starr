-- "Already here, never heard": songs in the library a member never played,
-- another selection every week.
--
-- Members who have mixes on get it too, built at the next run. Those with
-- mixes off get it when they turn mixes on again, like any family they
-- never chose. Additive: an older release ignores these rows.
INSERT INTO mix (member_id, family, enabled)
SELECT member_id, 'never_heard', 1 FROM mix_setting
WHERE true
ON CONFLICT (member_id, family) DO NOTHING;

UPDATE mix_setting SET build_after = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE build_after > strftime('%Y-%m-%dT%H:%M:%fZ', 'now');
