CREATE TABLE users (
  id            BIGINT AUTO_INCREMENT PRIMARY KEY,
  email         VARCHAR(190) NOT NULL UNIQUE,
  password_hash VARCHAR(255) NOT NULL,
  created_at    TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;

CREATE TABLE sessions (
  token_hash CHAR(64) PRIMARY KEY,
  user_id    BIGINT NOT NULL,
  expires_at DATETIME NOT NULL,
  FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;

CREATE TABLE trees (
  id         BIGINT AUTO_INCREMENT PRIMARY KEY,
  user_id    BIGINT NOT NULL,
  name       VARCHAR(200) NOT NULL,
  created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
  FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;

CREATE TABLE persons (
  id          BIGINT AUTO_INCREMENT PRIMARY KEY,
  tree_id     BIGINT NOT NULL,
  given_name  VARCHAR(150) NOT NULL DEFAULT '',
  surname     VARCHAR(150) NOT NULL DEFAULT '',
  sex         CHAR(1) NOT NULL DEFAULT 'U',
  birth_date  VARCHAR(60) NOT NULL DEFAULT '',
  birth_place VARCHAR(255) NOT NULL DEFAULT '',
  deceased    BOOLEAN NOT NULL DEFAULT FALSE,
  death_date  VARCHAR(60) NOT NULL DEFAULT '',
  death_place VARCHAR(255) NOT NULL DEFAULT '',
  notes       TEXT NOT NULL,
  UNIQUE KEY (tree_id, id),
  FOREIGN KEY (tree_id) REFERENCES trees(id) ON DELETE CASCADE,
  CHECK (sex IN ('M','F','U'))
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;

-- El parentesco es un grafo dirigido, no un arbol estricto: dos progenitores
-- pueden ser parientes entre si (incluso padre e hija). Solo se prohiben los
-- ciclos (ser antepasado de uno mismo), y eso lo comprueba la aplicacion.
CREATE TABLE parent_links (
  tree_id   BIGINT NOT NULL,
  parent_id BIGINT NOT NULL,
  child_id  BIGINT NOT NULL,
  kind      VARCHAR(10) NOT NULL DEFAULT 'birth',
  PRIMARY KEY (parent_id, child_id),
  KEY (tree_id),
  FOREIGN KEY (tree_id, parent_id) REFERENCES persons(tree_id, id) ON DELETE CASCADE,
  FOREIGN KEY (tree_id, child_id)  REFERENCES persons(tree_id, id) ON DELETE CASCADE,
  CHECK (kind IN ('birth','adopted'))
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;

CREATE TABLE unions (
  id             BIGINT AUTO_INCREMENT PRIMARY KEY,
  tree_id        BIGINT NOT NULL,
  partner_a      BIGINT NOT NULL,
  partner_b      BIGINT NOT NULL,
  married        BOOLEAN NOT NULL DEFAULT TRUE,
  marriage_date  VARCHAR(60) NOT NULL DEFAULT '',
  marriage_place VARCHAR(255) NOT NULL DEFAULT '',
  notes          TEXT NOT NULL,
  UNIQUE KEY (tree_id, id),
  FOREIGN KEY (tree_id, partner_a) REFERENCES persons(tree_id, id) ON DELETE CASCADE,
  FOREIGN KEY (tree_id, partner_b) REFERENCES persons(tree_id, id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;

CREATE TABLE media (
  id          BIGINT AUTO_INCREMENT PRIMARY KEY,
  tree_id     BIGINT NOT NULL,
  person_id   BIGINT NULL,
  union_id    BIGINT NULL,
  kind        VARCHAR(20) NOT NULL,
  title       VARCHAR(255) NOT NULL DEFAULT '',
  stored_name VARCHAR(80) NOT NULL UNIQUE,
  mime        VARCHAR(50) NOT NULL,
  size_bytes  BIGINT NOT NULL,
  FOREIGN KEY (tree_id) REFERENCES trees(id) ON DELETE CASCADE,
  FOREIGN KEY (tree_id, person_id) REFERENCES persons(tree_id, id) ON DELETE CASCADE,
  FOREIGN KEY (tree_id, union_id)  REFERENCES unions(tree_id, id) ON DELETE CASCADE,
  CHECK (kind IN ('photo','birth_cert','marriage_cert','death_cert','other'))
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
