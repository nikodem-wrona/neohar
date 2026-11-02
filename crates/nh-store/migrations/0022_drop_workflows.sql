-- neohar has no workflows any more. This migration removes the tables of their executions and
-- the mark of the hidden tabs that held the agents of workflow nodes. A tab that was hidden shows
-- in the tab bar from now on, with its pane and its agent. The reports of the executions stay in
-- the data directory.

DROP TABLE workflow_nodes;
DROP TABLE workflow_executions;

ALTER TABLE tabs DROP COLUMN hidden;

DELETE FROM projection_versions WHERE name IN ('workflows', 'workflow_executions');
