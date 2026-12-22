-- Until when the learner put a concept's check off ("Later"). NULL while it isn't put
-- off. The next check is the later of this and due_at. Kept apart from due_at, which
-- follows from the ratings alone: putting a check off isn't a review.
ALTER TABLE concepts ADD COLUMN put_off_until INTEGER;
