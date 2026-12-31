-- 0.3 ve öncesinin düz metin kayıtlarını bir kez şifreler.
UPDATE endpoints SET
    url = seal(url, 'endpoints.url:' || id),
    description = seal(description, 'endpoints.description:' || id),
    secret = seal(secret, 'endpoints.secret:' || id),
    old_secret = seal(old_secret, 'endpoints.old_secret:' || id);
UPDATE events SET body = seal(body, 'events.body:' || id), digest = mac(digest);
UPDATE attempts SET error = seal(error, 'attempts.error:' || id), response = seal(response, 'attempts.response:' || id);
UPDATE users SET name = seal(name, 'users.name:' || id);
UPDATE log SET user = seal(user, 'log.user:' || id), target = seal(target, 'log.target:' || id);
