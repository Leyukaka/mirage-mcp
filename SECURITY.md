# Politique de sécurité

Mirage est un honeypot **défensif**. Il ne contre-attaque pas, n'exécute pas les
commandes qu'un client envoie, et ne doit jamais contenir de secret réel.

## Signaler une vulnérabilité

Ouvrez un signalement privé GitHub sur ce dépôt : onglet **Security**, puis
**Report a vulnerability**.

N'ouvrez pas d'issue publique pour un défaut non corrigé.

Le fait que les outils factices répondent avec des données fabriquées est le
comportement voulu, pas une vulnérabilité. Les valeurs qui ressemblent à un
secret portent les marqueurs `mirage-fake-` et `not-a-credential`, et les
hôtes fabriqués sont sous `.invalid`. Ce ne sont pas des canaris.

`POST /mcp` et `GET /mcp` exposent ce leurre. Le listener refuse un corps
au-delà de 64 Kio, une 65e connexion simultanée, et une requête qui dépasse
15 s. Aucune de ces réponses n'exécute l'argument du client.

## Ce qui n'est pas un secret

Les jetons canaris, quand une version ultérieure les émettra, sont créés à
l'exécution. Aucun n'est présent dans le dépôt ni dans l'image. Ne commitez pas
de `.env`, de clé, de certificat ou de capture contenant un secret.
