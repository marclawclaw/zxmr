//! The manual price-feed program on LEZ (testnet only), following LEZ's
//! oracle standard: `zxmr_actors::feed`.

lee_core::actor_entrypoint!(raw zxmr_actors::feed::handle_message);
