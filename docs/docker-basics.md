# build and run the container (dev sandbox)
docker compose up -d --build

# Start a session called "claude", or reattach if it already exists (use this every time)
docker compose exec dev tmux new -A -s claude-session

# Inside tmux: run Claude from the project root
claude                     # or: claude -c  to continue the last chat

# Detach (Claude keeps running in the container):  press  Ctrl+b  then  d

# Reattach later, from any terminal
docker compose exec dev tmux attach -t claude-session

# List sessions
docker compose exec dev tmux ls

# End a session for good
docker compose exec dev tmux kill-session -t claude-session

# stop the container BUT retaining the volume data (data never lost)
docker compose down

# (OR) stop the container + removing the volume data
docker compose down -v

PS. detach in the normal way
Detach rather than exit: press Ctrl+b, let go, then press d. (tmux)

# claude: 1 windows (created ...)
docker compose exec dev tmux ls

# reattach
docker compose exec dev tmux new -A -s claude-session


# -=-=-=-=-=-==-=-=- 

# build and run the container (dev sandbox)
docker compose up -d --build

# telnet into the container and run claude interactively
docker compose exec dev bash        # opens a shell inside the sandbox, in /workspace
claude                              # then chat with Claude from there

# (OR) start claude code and login... 
docker compose exec dev claude

# stop the container BUT retaining the volume data (data never lost)
docker compose down

# (OR) stop the container + removing the volume data
docker compose down -v
