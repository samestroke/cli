package com.acme.shop.service;

import com.acme.shop.model.*;
import com.acme.shop.model.Order.Status;

@Deprecated
public class OrderService {
    private final Repository<Order, Long> orders;
    private Status defaultStatus;
    private static OrderService instance;

    OrderService(Repository<Order, Long> orders) {
        this.orders = orders;
    }

    public <T extends Order> T place(T order, Product.Category category) {
        class Local {}
        return order;
    }
}
