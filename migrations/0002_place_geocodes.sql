CREATE TABLE place_geocodes (
  place_key    VARCHAR(255) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin PRIMARY KEY,
  found        BOOLEAN NOT NULL,
  city         VARCHAR(255) NULL,
  display_name TEXT NULL,
  latitude     DOUBLE NULL,
  longitude    DOUBLE NULL,
  cached_at    TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;

CREATE TABLE geocode_rate_limit (
  id                TINYINT NOT NULL PRIMARY KEY,
  last_requested_at DATETIME(6) NOT NULL
) ENGINE=InnoDB;

INSERT INTO geocode_rate_limit (id, last_requested_at)
VALUES (1, '1970-01-01 00:00:00.000000');
